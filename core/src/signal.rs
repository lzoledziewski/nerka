//! Signals: named values that rows carry (`docs/dev/sources-and-signals.md` →
//! "What a signal is").
//!
//! v1 defines a signal by an explicit capture: an NFD query plus the named
//! regex group to take the value from. A row carries the value when the
//! query matches it and the group captured something. NFD refers to
//! signals as `@name` ([`crate::dsl`]); definitions live outside the
//! language, per tab.
//!
//! A row that carries a value is an **event**; the **state** is the value
//! the signal holds, set by each event until the next one (on the event
//! row itself it is already the new value). [`SignalDef::series`] collects
//! a signal's events in one pass per file and caches them with the
//! definition; the state at a row is then the last event at or before it.
//! In a view of several files each file has its own events, so a state
//! never carries over into the next file.
//!
//! **Time** is a signal too ([`SignalKind::Time`], values in seconds since
//! the epoch, `crate::time`): a source that knows its lines' times (DLT's
//! receive time) gives the built-in `@time` ([`SignalDef::source_time`]);
//! plain text captures one. A tab's [`Clock`] is the time its lines are
//! plotted and compared at.
//!
//! Signals come from three places: definitions the user writes (saved
//! as spec lines, [`crate::saved::SpecList`]), the named groups of the queries
//! picked in a selection ([`query_signals`], kinds from the values unless
//! the pack pins them), and the source itself (`@time`). Later: FIBEX.
//!
//! A signal's **scope** ([`SignalScope`]) says where its events come from:
//! every line, or only the lines the tab's filter keeps (for the panel and
//! the plot; a filter can't use such a signal, it would depend on itself).
//!
//! **Lifecycles** ([`crate::lifecycle`], `docs/dev/lifecycles.md`): a lifecycle
//! is a signal too (`@ecu1`: the number of the lifecycle a line is in, an
//! event where one starts). A signal bound to one (`per(ecu1)`) only
//! resets at each start (owner, 2026-11-07: its own query decides its
//! lines): its state on a line is the last event since the line's
//! lifecycle started (not the file's), else its `default`, else unset.
//! A default isn't an event (`.event` and `.changed` don't see it); a UI
//! shows it as assumed. Without `per`, a default applies from each file's
//! start.
//!
//! Spec text (CLI `--signal`, the saved file; one line each):
//!
//! ```text
//! spec  := [ "off " ] NAME [ "(" GROUP ")" ] ( ":" PART )* "=" QUERY
//!        | [ "off " ] "lifecycle " LIFECYCLE-SPEC -- crate::lifecycle
//!                                           -- off: kept, not computed
//! PART  := KIND | SCOPE | "per(" LIFECYCLE ")" | "default(" VALUE ")"
//!        | "value(" EXPR ")"   -- the value worked out on the line
//!                              (value.rs); QUERY may then be empty
//! KIND  := num | enum | time           -- default num
//! SCOPE := all | filtered              -- default all
//! GROUP := regex group name            -- default NAME
//! VALUE := a number (num) or text (enum); time signals take none
//! ```
//!
//! e.g. `speed=/speed=(?<speed>\d+)/`, `gear(g):enum=apid == NAV AND payload ~ /gear (?<g>\w)/`
//! or `ota(s):enum:per(boot):default(idle)=/OTA state=(?<s>\w+)/`.
//!
//! **Advanced values** (`value(EXPR)`, `signal/value.rs`, docs/dev/signal-values.md):
//! the value is worked out on each line the query matches, from constants,
//! the line's groups (`$g`) and signals' states (`@x`, on the line, as a
//! filter reads it; the signal's own `@name` is its state before the
//! line, so a counter works). The query still can't use signals. Without
//! a query the value is worked out again on every event of a signal it
//! reads, and a filter can't use the signal ([`SignalDef::is_queryable`]).
//! Signals reading each other in a circle are an error; lifecycles don't
//! use signals with a value.

use crate::dsl::{Cond, DslError, Expr, FieldTest, Query};
use crate::engine::search::{Filter, Matcher, scan};
use crate::event::{Event, FieldDef, FieldValue};
use crate::lifecycle::{LifecycleDef, Lifecycles};
use crate::time::{TIME_OF_DAY_END, format_time, parse_time};
use crate::{LineNo, LogSource, Progress};
use rayon::prelude::*;
use regex::bytes::Regex;
use std::sync::{Arc, Mutex, OnceLock};

mod collect;
mod value;

use value::{Inputs, Val, ValueExpr};

/// How a signal is set up, apart from its name and query: a saved signal's
/// spec between its name and `=` (`:enum:filtered:per(ecu1):default(idle)`),
/// and a pack query's `signals:` attribute for a named group (owner,
/// 2026-11-14: a query signal takes the same options; the pack gives the
/// defaults, a tab overrides them). `None`: not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignalOptions {
    pub kind: Option<SignalKind>,
    pub scope: Option<SignalScope>,
    /// The lifecycle it is bound to (`per(NAME)`).
    pub per: Option<String>,
    /// Its state where no event set it (`default(VALUE)`), as written.
    pub default: Option<String>,
    /// An advanced value (`value(EXPR)`), as written.
    pub value: Option<String>,
}

impl SignalOptions {
    /// `:`-separated words: a kind (`num`, `enum`, `time`), a scope (`all`,
    /// `filtered`), `per(LIFECYCLE)`, `default(VALUE)`, `value(EXPR)`, in
    /// any order (a `:` inside parentheses or quotes doesn't separate).
    pub fn parse(words: &str) -> Result<SignalOptions, SignalError> {
        let mut o = SignalOptions::default();
        for w in split_top(words, ':') {
            let w = w.trim();
            let lower = w.to_ascii_lowercase();
            let arg = |key: &str| {
                lower.starts_with(key).then(|| w[key.len()..].strip_suffix(')')).flatten().map(str::to_owned)
            };
            if let Some(p) = arg("per(") {
                if !crate::pack::is_name_with_params(p.trim()) {
                    return Err(SignalError::Spec(format!("per({p}): not a lifecycle's name")));
                }
                o.per = Some(p.trim().to_owned());
                continue;
            }
            if let Some(d) = arg("default(") {
                o.default = Some(d);
                continue;
            }
            if let Some(v) = arg("value(") {
                // Said when it is read (a pack's line), not when it is used.
                parse_value(&v)?;
                o.value = Some(v.trim().to_owned());
                continue;
            }
            match lower.as_str() {
                "all" => o.scope = Some(SignalScope::All),
                "filtered" => o.scope = Some(SignalScope::Filtered),
                k => o.kind = Some(SignalKind::parse(k).ok_or_else(|| {
                    SignalError::Spec(format!(
                        "unknown kind or scope '{w}' (num, enum, time; all, filtered; per(LIFECYCLE), default(VALUE), \
                         value(EXPR))"
                    ))
                })?),
            }
        }
        Ok(o)
    }

    /// The words [`Self::parse`] reads back, kind first; empty if none.
    pub fn spec(&self) -> String {
        let mut words: Vec<String> = Vec::new();
        if let Some(k) = self.kind {
            words.push(k.as_str().to_owned());
        }
        if self.scope == Some(SignalScope::Filtered) {
            words.push("filtered".into());
        }
        if let Some(p) = &self.per {
            words.push(format!("per({p})"));
        }
        if let Some(d) = &self.default {
            words.push(format!("default({d})"));
        }
        if let Some(v) = &self.value {
            words.push(format!("value({v})"));
        }
        words.join(":")
    }

    /// These options where given, `base`'s where not (a tab's over a pack's).
    pub fn over(&self, base: &SignalOptions) -> SignalOptions {
        SignalOptions {
            kind: self.kind.or(base.kind),
            scope: self.scope.or(base.scope),
            per: self.per.clone().or_else(|| base.per.clone()),
            default: self.default.clone().or_else(|| base.default.clone()),
            value: self.value.clone().or_else(|| base.value.clone()),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == SignalOptions::default()
    }

    /// `def` with these options' scope, lifecycle, value and default (its
    /// kind is set where it is made: a default is read in it).
    pub fn apply(&self, def: SignalDef) -> Result<SignalDef, SignalError> {
        def.with_scope(self.scope.unwrap_or_default())
            .with_per(self.per.as_deref())
            .with_value(self.value.as_deref())?
            .with_default(self.default.as_deref())
    }
}

/// Where a signal's events come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignalScope {
    /// Every line of the file.
    #[default]
    All,
    /// Only the lines the tab's filter keeps (panel and plot only).
    Filtered,
}

impl SignalScope {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalScope::All => "all",
            SignalScope::Filtered => "filtered",
        }
    }
}

/// Which side of a signal a condition looks at (`@x`, `@x.event`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalView {
    /// The value the signal holds at the row (`@x`, `@x.state`).
    State,
    /// A value received on the row (`@x.event`).
    Event,
    /// An event that changed the state (`@x.changed`).
    Changed,
    /// Seconds since the state at the row began: its value's last change,
    /// a start of the lifecycle it is bound to, or of its file
    /// (`@x.elapsed`); for a lifecycle, since its start.
    Elapsed,
    /// Seconds until the state changes again (`@x.remaining`); for a
    /// lifecycle, until its last line.
    Remaining,
}

impl SignalView {
    pub fn parse(s: &str) -> Option<SignalView> {
        match s.to_ascii_lowercase().as_str() {
            "state" => Some(SignalView::State),
            "event" => Some(SignalView::Event),
            "changed" => Some(SignalView::Changed),
            "elapsed" => Some(SignalView::Elapsed),
            "remaining" => Some(SignalView::Remaining),
            _ => None,
        }
    }
}

/// A value borrowed from a series or a row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueRef<'a> {
    Num(f64),
    Enum(&'a [u8]),
}

impl ValueRef<'_> {
    pub fn to_value(self) -> SignalValue {
        match self {
            ValueRef::Num(n) => SignalValue::Num(n),
            ValueRef::Enum(t) => SignalValue::Enum(t.to_vec()),
        }
    }
}

impl SignalValue {
    pub fn as_ref(&self) -> ValueRef<'_> {
        match self {
            SignalValue::Num(n) => ValueRef::Num(*n),
            SignalValue::Enum(t) => ValueRef::Enum(t),
        }
    }
}

/// The events of one signal in one file: rows ascending, one value each.
#[derive(Debug)]
pub struct Events {
    rows: Vec<LineNo>,
    values: Values,
}

#[derive(Debug)]
enum Values {
    Num(Vec<f64>),
    /// Interned: an id per event into `table`.
    Enum {
        ids: Vec<u32>,
        table: Vec<Vec<u8>>,
    },
}

impl Events {
    /// A `num` or `time` signal's events.
    fn numbers(rows: Vec<LineNo>, mut nums: Vec<f64>, kind: SignalKind) -> Events {
        if kind == SignalKind::Time {
            // A time of day that goes back by more than 12 hours passed
            // midnight: it is on the next day.
            let (mut day, mut prev) = (0.0, f64::NEG_INFINITY);
            for n in nums.iter_mut().filter(|n| (0.0..TIME_OF_DAY_END).contains(*n)) {
                if *n + day < prev - TIME_OF_DAY_END / 2.0 {
                    day += TIME_OF_DAY_END;
                }
                *n += day;
                prev = *n;
            }
        }
        Events { rows, values: Values::Num(nums) }
    }

    fn build(found: Vec<(LineNo, SignalValue)>, kind: SignalKind) -> Events {
        let rows = found.iter().map(|(r, _)| *r).collect();
        let values = match kind {
            SignalKind::Num | SignalKind::Time => {
                let nums = found.iter().map(|(_, v)| if let SignalValue::Num(n) = v { *n } else { f64::NAN }).collect();
                return Events::numbers(rows, nums, kind);
            }
            SignalKind::Enum => {
                let mut index = std::collections::HashMap::new();
                let mut table = Vec::new();
                let ids = found
                    .into_iter()
                    .map(|(_, v)| {
                        let text = match v {
                            SignalValue::Enum(t) => t,
                            SignalValue::Num(n) => n.to_string().into_bytes(),
                        };
                        *index.entry(text).or_insert_with_key(|t: &Vec<u8>| {
                            table.push(t.clone());
                            (table.len() - 1) as u32
                        })
                    })
                    .collect();
                Values::Enum { ids, table }
            }
        };
        Events { rows, values }
    }

    /// The last event on a row at or before `limit` (before it, if not
    /// `inclusive`); `None` for `limit` means every row.
    fn last_until(&self, limit: Option<LineNo>, inclusive: bool) -> Option<usize> {
        let n = match limit {
            Some(l) => self.rows.partition_point(|&r| if inclusive { r <= l } else { r < l }),
            None => self.rows.len(),
        };
        n.checked_sub(1)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The events on rows `keep` holds (both ascending).
    fn within(&self, keep: &[LineNo]) -> Events {
        let mut idx = Vec::new();
        let mut j = 0;
        for (i, &r) in self.rows.iter().enumerate() {
            j += keep[j..].partition_point(|&k| k < r);
            if keep.get(j) == Some(&r) {
                idx.push(i);
            }
        }
        let rows = idx.iter().map(|&i| self.rows[i]).collect();
        let values = match &self.values {
            Values::Num(v) => Values::Num(idx.iter().map(|&i| v[i]).collect()),
            Values::Enum { ids, table } => {
                Values::Enum { ids: idx.iter().map(|&i| ids[i]).collect(), table: table.clone() }
            }
        };
        Events { rows, values }
    }

    /// Row and value of the `i`-th event.
    pub fn get(&self, i: usize) -> (LineNo, ValueRef<'_>) {
        let v = match &self.values {
            Values::Num(v) => ValueRef::Num(v[i]),
            Values::Enum { ids, table } => ValueRef::Enum(&table[ids[i] as usize]),
        };
        (self.rows[i], v)
    }

    /// Index of the event on `row`.
    fn event(&self, row: LineNo) -> Option<usize> {
        self.rows.binary_search(&row).ok()
    }

    /// Index of the event that set the state at `row`.
    fn state(&self, row: LineNo) -> Option<usize> {
        self.rows.partition_point(|&r| r <= row).checked_sub(1)
    }

    /// The `i`-th event changed the state (the first one always does).
    fn changed(&self, i: usize) -> bool {
        i == 0
            || match &self.values {
                Values::Num(v) => v[i] != v[i - 1],
                Values::Enum { ids, .. } => ids[i] != ids[i - 1],
            }
    }
}

/// Identity of a source for the cache: its address and line count.
pub(crate) fn source_key(source: &dyn LogSource) -> (usize, LineNo) {
    (source.data_id(), source.line_count())
}

/// A signal's events in a source: one [`Events`] per file.
#[derive(Debug, Clone)]
pub struct SignalSeries {
    key: (usize, LineNo),
    /// (first line in the source, key of the file's own source, events).
    parts: Vec<Part>,
    /// The lifecycles of a signal bound to one (or of a lifecycle).
    life: Option<Arc<Lifecycles>>,
    /// The state where no event set it (in its lifecycle, or its file).
    default: Option<SignalValue>,
    /// Where its states start, made once ([`Self::runs`]); shared by its
    /// clones (the cache's and a query's).
    runs: Arc<OnceLock<Runs>>,
}

/// A value received on a line ([`SignalSeries::received`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Received<'a> {
    pub value: ValueRef<'a>,
    /// The state held before it; none before the first event.
    pub before: Option<ValueRef<'a>>,
    /// The event changed the state (`@x.changed`; the first one does).
    pub changed: bool,
}

/// Where each state of a signal starts in a source, and when, for
/// `.elapsed` and `.remaining` (owner, 2026-12-11: from the value's last
/// change, not its last event). A state starts where the value changes,
/// where a lifecycle the signal is bound to starts, and where a file starts
/// (a state doesn't carry into the next one); one no event set (without a
/// default) has no value.
#[derive(Debug, Default)]
pub struct Runs {
    /// Rows of the whole source, ascending.
    starts: Vec<LineNo>,
    /// The time of each start's row, if it has one.
    times: Vec<Option<f64>>,
    /// Whether the state has a value.
    valued: Vec<bool>,
}

impl Runs {
    /// Seconds row `row` (at time `t`) is into its state (`Elapsed`), or
    /// before the next one starts (`Remaining`; none after the last).
    pub fn at(&self, row: LineNo, t: f64, view: SignalView) -> Option<f64> {
        let i = self.starts.partition_point(|&s| s <= row).checked_sub(1)?;
        if !self.valued[i] {
            return None;
        }
        match view {
            SignalView::Remaining => Some(self.times.get(i + 1).copied().flatten()? - t),
            _ => Some(t - self.times[i]?),
        }
    }
}

impl SignalSeries {
    /// The part and its file-local row for `row` of the source `key` (the
    /// whole source, or one of its files, as the engine scans them).
    fn locate_part(&self, key: (usize, LineNo), row: LineNo) -> Option<(usize, LineNo)> {
        if key == self.key {
            let i = self.parts.partition_point(|p| p.0 <= row).checked_sub(1)?;
            return Some((i, row - self.parts[i].0));
        }
        self.parts.iter().position(|p| p.1 == key).map(|i| (i, row))
    }

    /// Row `line` of `src` (the whole source or one of its files, as the
    /// engine scans them) as a row of the whole source.
    pub fn whole_row(&self, src: &dyn LogSource, line: LineNo) -> Option<LineNo> {
        let (p, local) = self.locate_part(source_key(src), line)?;
        Some(self.parts[p].0 + local)
    }

    /// Where its states start ([`Runs`]), made once from `source`, the
    /// whole source it was collected from; `None` if they aren't made yet
    /// and `source` is one of its files.
    pub fn runs(&self, source: &dyn LogSource) -> Option<&Runs> {
        if let Some(r) = self.runs.get() {
            return Some(r);
        }
        if source_key(source) != self.key {
            return None;
        }
        Some(self.runs.get_or_init(|| self.make_runs(source)))
    }

    fn make_runs(&self, source: &dyn LogSource) -> Runs {
        // Bound to a lifecycle, a state carries over into the next file
        // once one has started; before that, and unbound, it doesn't.
        let mut resets: Vec<LineNo> = match &self.life {
            Some(l) => {
                let first = l.lives.first().map_or(LineNo::MAX, |x| x.first);
                let files = self.parts.iter().map(|p| p.0).filter(|&r| r < first);
                files.chain(l.lives.iter().map(|x| x.first)).collect()
            }
            None => self.parts.iter().map(|p| p.0).collect(),
        };
        resets.sort_unstable();
        resets.dedup();
        let mut rows: Vec<LineNo> = self.iter().map(|(r, _)| r).chain(resets.iter().copied()).collect();
        rows.sort_unstable();
        rows.dedup();
        let mut runs = Runs::default();
        let mut last: Option<SignalValue> = None;
        for r in rows {
            let now = self.state_at(r).map(|(_, v)| v.to_value());
            if runs.starts.is_empty() || now != last || resets.binary_search(&r).is_ok() {
                runs.starts.push(r);
                runs.times.push(source.time(r));
                runs.valued.push(now.is_some());
                last = now;
            }
        }
        runs
    }

    /// The lifecycles it is bound to.
    /// Whether `other` holds the same events: the same collected ones per
    /// file, lifecycles and default (what a plot lane built from one shows
    /// fits the other).
    pub fn same_as(&self, other: &SignalSeries) -> bool {
        let same_life = match (&self.life, &other.life) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.key == other.key
            && self.default == other.default
            && same_life
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| a.0 == b.0 && a.1 == b.1 && Arc::ptr_eq(&a.2, &b.2))
    }

    pub fn lifecycles(&self) -> Option<&Arc<Lifecycles>> {
        self.life.as_ref()
    }

    /// The first row of each of its files in the source (a state doesn't
    /// carry over into the next file, unless bound to a lifecycle that
    /// has started).
    pub fn file_starts(&self) -> impl Iterator<Item = LineNo> + '_ {
        self.parts.iter().map(|p| p.0)
    }

    /// The value of `view` at `line` of `src` (the whole source or one of
    /// its parts, as the engine scans them): the outer `None` if `src`
    /// isn't one of them. Follows the lifecycle and the default.
    pub fn view(&self, src: &dyn LogSource, line: LineNo, view: SignalView) -> Option<Option<ValueRef<'_>>> {
        let (p, local) = self.locate_part(source_key(src), line)?;
        let ev = &*self.parts[p].2;
        let default = self.default.as_ref().map(SignalValue::as_ref);
        let bound = self.bound(p, local);
        Some(match (view, bound) {
            (SignalView::State | SignalView::Elapsed | SignalView::Remaining, None) => {
                view_at(ev, local, SignalView::State).or(default)
            }
            (SignalView::State | SignalView::Elapsed | SignalView::Remaining, Some(first)) => {
                self.state_since(p, local, first, true).map(|x| x.1).or(default)
            }
            (SignalView::Event, _) => view_at(ev, local, view),
            (SignalView::Changed, None) => view_at(ev, local, view),
            (SignalView::Changed, Some(first)) => {
                let v = view_at(ev, local, SignalView::Event);
                let before = self.state_since(p, local, first, false).map(|x| x.1).or(default);
                v.filter(|v| before != Some(*v))
            }
        })
    }

    /// The state at `row` of the whole source `src` (that the series was
    /// made for): the row of the event that set it (`None`: the default,
    /// assumed) and its value.
    pub fn state_at(&self, row: LineNo) -> Option<(Option<LineNo>, ValueRef<'_>)> {
        let default = || self.default.as_ref().map(|d| (None, d.as_ref()));
        let Some((p, local)) = self.locate_part(self.key, row) else { return default() };
        match self.bound(p, local) {
            Some(first) => self.state_since(p, local, first, true).map(|(r, v)| (Some(r), v)).or_else(default),
            None => self.state(row).map(|(r, v)| (Some(r), v)).or_else(default),
        }
    }

    /// The first row of the lifecycle of row `local` of part `p`, if the
    /// signal is bound and a lifecycle has started there.
    fn bound(&self, p: usize, local: LineNo) -> Option<LineNo> {
        let (_, l) = self.life.as_ref()?.at(self.parts[p].0 + local)?;
        Some(l.first)
    }

    /// The last event at or before (`inclusive`) or before `local` of part
    /// `p`, within its lifecycle (from `first`): its row in the source and
    /// value. Looks back through earlier files.
    fn state_since(&self, p: usize, local: LineNo, first: LineNo, inclusive: bool) -> Option<(LineNo, ValueRef<'_>)> {
        let mut q = p;
        let mut limit = Some(local);
        loop {
            let (start, _, ev) = &self.parts[q];
            if let Some(i) = ev.last_until(limit, inclusive) {
                let (r, v) = ev.get(i);
                return (start + r >= first).then_some((start + r, v));
            }
            if *start <= first || q == 0 {
                return None;
            }
            q -= 1;
            limit = None;
        }
    }

    fn whole(&self, row: LineNo) -> Option<(&Events, LineNo, LineNo)> {
        let i = self.parts.partition_point(|p| p.0 <= row).checked_sub(1)?;
        let (first, _, ev) = &self.parts[i];
        Some((ev, row - first, *first))
    }

    /// The state at `row`: the event that set it (its row) and its value.
    pub fn state(&self, row: LineNo) -> Option<(LineNo, ValueRef<'_>)> {
        let (ev, local, first) = self.whole(row)?;
        ev.state(local).map(|i| ev.get(i)).map(|(r, v)| (r + first, v))
    }

    /// The value received on `row`, if it is an event.
    pub fn event(&self, row: LineNo) -> Option<ValueRef<'_>> {
        let (ev, local, _) = self.whole(row)?;
        ev.event(local).map(|i| ev.get(i).1)
    }

    /// Whether the event on `row` (if any) changed the state.
    pub fn changed(&self, row: LineNo) -> bool {
        self.whole(row).is_some_and(|(ev, local, _)| ev.event(local).is_some_and(|i| ev.changed(i)))
    }

    /// The value received on `row` of the whole source, if it is an event,
    /// with the state held before it: what a reader is told of a line. By
    /// the rules of `@x.changed`: a file, or a lifecycle the signal is
    /// bound to, starts it again, from its default if it has one.
    pub fn received(&self, row: LineNo) -> Option<Received<'_>> {
        let (p, local) = self.locate_part(self.key, row)?;
        let ev = &*self.parts[p].2;
        let i = ev.event(local)?;
        let value = ev.get(i).1;
        let default = self.default.as_ref().map(SignalValue::as_ref);
        let (before, changed) = match self.bound(p, local) {
            Some(first) => {
                let before = self.state_since(p, local, first, false).map(|x| x.1).or(default);
                (before, before != Some(value))
            }
            None => (i.checked_sub(1).map(|b| ev.get(b).1).or(default), ev.changed(i)),
        };
        Some(Received { value, before, changed })
    }

    /// Every event, in row order: (row in the source, value).
    pub fn iter(&self) -> impl Iterator<Item = (LineNo, ValueRef<'_>)> {
        self.parts
            .iter()
            .flat_map(|(first, _, ev)| (0..ev.len()).map(move |i| ev.get(i)).map(move |(r, v)| (r + first, v)))
    }

    pub fn len(&self) -> usize {
        self.parts.iter().map(|p| p.2.len()).sum()
    }

    /// Only the events on `lines` (rows of the whole source, ascending):
    /// a [`SignalScope::Filtered`] signal's view.
    pub fn within(&self, lines: &[LineNo]) -> SignalSeries {
        let parts = self
            .parts
            .iter()
            .map(|(first, key, ev)| {
                let local: Vec<LineNo> = lines
                    .iter()
                    .filter(|&&l| l >= *first && l - first < ev.rows.last().map_or(0, |&r| r + 1))
                    .map(|&l| l - first)
                    .collect();
                (*first, *key, Arc::new(ev.within(&local)))
            })
            .collect();
        SignalSeries {
            key: self.key,
            parts,
            life: self.life.clone(),
            default: self.default.clone(),
            runs: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Look up `row` of the source `key` in `events`: the value of `view`.
pub(crate) fn view_at(events: &Events, row: LineNo, view: SignalView) -> Option<ValueRef<'_>> {
    match view {
        SignalView::State | SignalView::Elapsed | SignalView::Remaining => events.state(row).map(|i| events.get(i).1),
        SignalView::Event => events.event(row).map(|i| events.get(i).1),
        SignalView::Changed => events.event(row).filter(|&i| events.changed(i)).map(|i| events.get(i).1),
    }
}

/// Files' events built so far, shared by every copy of a definition.
type Cache = Arc<Mutex<Vec<((usize, LineNo), Arc<Events>)>>>;

/// Files kept in a definition's cache at most.
const CACHED_FILES: usize = 64;

/// A file's events in a source: (first line in the source, key of the
/// file's own source, events).
type Part = (LineNo, (usize, LineNo), Arc<Events>);

/// A built-in signal's events (a lifecycle's starts, a check's results) as
/// last built, shared by every copy of a definition: the same `Arc`s each
/// time, so what keeps events by identity (the plot's lanes) sees them
/// unchanged. Bug (owner, 2026-11-16): built anew on every call, a check's
/// signal in the plot looked changed every frame, and the lanes built with
/// it on a thread were thrown away and started again, for ever.
type Built = Arc<Mutex<Option<BuiltParts>>>;

#[derive(Debug)]
struct BuiltParts {
    /// The source, and the lifecycles they were built from (held, so the
    /// address can't be another's).
    key: (usize, LineNo),
    life: Option<Arc<Lifecycles>>,
    parts: Vec<Part>,
    /// Lines more than one query of a signal with values matched.
    overlaps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    /// The capture read as a number (decimal, float or `0x` hex).
    Num,
    /// The captured text.
    Enum,
    /// The capture read as a time (`crate::time::parse_time`): seconds
    /// since the epoch, or a time of day.
    Time,
}

impl SignalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalKind::Num => "num",
            SignalKind::Enum => "enum",
            SignalKind::Time => "time",
        }
    }

    pub fn parse(s: &str) -> Option<SignalKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "num" => Some(SignalKind::Num),
            "enum" => Some(SignalKind::Enum),
            "time" => Some(SignalKind::Time),
            _ => None,
        }
    }
}

/// The value a row carries.
#[derive(Debug, Clone, PartialEq)]
pub enum SignalValue {
    Num(f64),
    Enum(Vec<u8>),
}

impl std::fmt::Display for SignalValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignalValue::Num(n) => write!(f, "{n}"),
            SignalValue::Enum(t) => f.write_str(&String::from_utf8_lossy(t)),
        }
    }
}

/// What is wrong with a definition, by the part it is in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignalError {
    #[error("name: {0}")]
    Name(String),
    #[error("group: {0}")]
    Group(String),
    #[error("query: {0}")]
    Query(DslError),
    /// A spec line that isn't `NAME[(GROUP)][:KIND]=QUERY`.
    #[error("{0}")]
    Spec(String),
}

/// Where a signal's values come from, if not from a capture.
#[derive(Debug, Clone)]
enum Builtin {
    /// A capture (or a message's argument).
    No,
    /// The built-in `@time`: the source's own time of each line.
    Time,
    /// The built-in `@line`: each row's line in its own file (owner,
    /// 2026-11-25: "it could become a signal, just like file").
    Line,
    /// A lifecycle: its number for the line's key.
    Life(Arc<LifecycleDef>),
    /// A check's occurrences in one source ([`crate::check`]).
    Check(Arc<CheckEvents>),
}

/// The events a check gives its signal: rows of the whole source it ran
/// on (`key`), ascending, a value each.
#[derive(Debug)]
pub struct CheckEvents {
    key: (usize, LineNo),
    events: Vec<(LineNo, SignalValue)>,
}

#[derive(Debug, Clone)]
pub struct SignalDef {
    name: String,
    kind: SignalKind,
    group: String,
    query: Query,
    cache: Cache,
    builtin: Builtin,
    built: Built,
    scope: SignalScope,
    /// The lifecycle it is bound to (`per(NAME)`), and that lifecycle once
    /// [`Signals`] links it.
    per: Option<String>,
    life: Option<Arc<LifecycleDef>>,
    /// Its state where no event set it.
    default: Option<SignalValue>,
    /// Switched off: kept (saved) but not computed nor usable in queries
    /// (owner, 2026-11-07); `off ` before its spec line.
    off: bool,
    /// The selection queries it comes from (their names); empty for one
    /// the user defined.
    queries: Vec<String>,
    /// The value is this argument of the matching lines' messages
    /// ([`LogSource::argument`]), not a capture.
    argument: Option<usize>,
    /// The profiles it comes from (a text file's `signal` clause), each
    /// file's own: edited there, not in the Signals panel.
    profiles: Vec<String>,
    /// An advanced value, in place of the group's capture.
    value: Option<Arc<ValueSig>>,
}

/// A signal's advanced value (`value(EXPR)`), with the signals it reads.
#[derive(Debug)]
struct ValueSig {
    /// Where its values come from: its own query (one branch), or each
    /// picked query that feeds it, with that query's value (owner: a
    /// value belongs to its query). On a line several match, the first.
    branches: Vec<Branch>,
    /// No query: worked out on its inputs' events, and not queryable.
    recomputed: bool,
    /// The signals the values read (its own name aside), linked by name
    /// ([`Signals::link`]).
    inputs: Vec<Arc<SignalDef>>,
    /// Why it can't be worked out: a signal it reads isn't defined, is
    /// `filtered`, or reads it back.
    broken: Option<String>,
    /// A branch's value that doesn't fit its query (a group it doesn't
    /// capture, an expression that doesn't parse).
    invalid: Option<String>,
}

/// One query that feeds a signal with a value.
#[derive(Debug, Clone)]
struct Branch {
    /// The picked query (empty: the signal's own query).
    from: String,
    query: Query,
    /// `None`: the capture of the signal's group, as without a value.
    expr: Option<ValueExpr>,
}

impl ValueSig {
    fn own(query: Query, expr: ValueExpr, recomputed: bool) -> ValueSig {
        let branches = vec![Branch { from: String::new(), query, expr: Some(expr) }];
        ValueSig { branches, recomputed, inputs: Vec::new(), broken: None, invalid: None }
    }

    /// The signals its values read, each once.
    fn signals(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in self.branches.iter().filter_map(|b| b.expr.as_ref()).flat_map(|e| e.signals()) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }

    /// The signals its values read with the side read, each once.
    fn reads(&self) -> Vec<(String, SignalView)> {
        let mut out: Vec<(String, SignalView)> = Vec::new();
        for r in self.branches.iter().filter_map(|b| b.expr.as_ref()).flat_map(|e| e.reads()) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }
}

/// The query of a signal with a value and no query: never searched.
const NO_QUERY: &str = "/(?<no_query>)/";

impl SignalDef {
    /// `group` defaults to `name`. The query is compiled but not bound:
    /// that happens per source, with the filter that uses the signal.
    pub fn new(name: &str, kind: SignalKind, query: &str, group: Option<&str>) -> Result<SignalDef, SignalError> {
        let name = name.trim();
        if !is_name(name) {
            return Err(SignalError::Name(format!("'{name}' isn't a name (letters, digits and _, not first a digit)")));
        }
        let group = group.map(str::trim).filter(|g| !g.is_empty()).unwrap_or(name);
        let query = Query::compile(query).map_err(SignalError::Query)?;
        if uses_signals(query.expr()) {
            return Err(SignalError::Query(DslError { msg: "a signal can't use other signals".into(), pos: 0 }));
        }
        let mut groups = Vec::new();
        positive_regexes(query.expr(), false, &mut |re| {
            groups.extend(re.capture_names().flatten().map(str::to_owned));
        });
        if !groups.iter().any(|g| g == group) {
            let have = if groups.is_empty() {
                "the query has no named groups: write (?<name>…)".to_owned()
            } else {
                format!("the query has: {}", groups.join(", "))
            };
            return Err(SignalError::Group(format!("no regex captures '{group}' ({have})")));
        }
        Ok(SignalDef {
            name: name.to_ascii_lowercase(),
            kind,
            group: group.to_owned(),
            query,
            cache: Cache::default(),
            builtin: Builtin::No,
            built: Built::default(),
            scope: SignalScope::All,
            per: None,
            life: None,
            default: None,
            off: false,
            queries: Vec::new(),
            argument: None,
            profiles: Vec::new(),
            value: None,
        })
    }

    /// A signal whose value is argument `index` of the messages `query`
    /// matches (e.g. `mid == 11 AND ecu == "ECU1"`): a FIBEX-described
    /// message's argument, no regex. `from` says where it comes from (for
    /// a UI).
    pub fn argument(
        name: &str,
        kind: SignalKind,
        query: &str,
        index: usize,
        from: &str,
    ) -> Result<SignalDef, SignalError> {
        if !is_name(name) {
            return Err(SignalError::Name(format!("'{name}' isn't a name (letters, digits and _, not first a digit)")));
        }
        Ok(SignalDef {
            name: name.to_ascii_lowercase(),
            kind,
            group: name.to_owned(),
            query: Query::compile(query).map_err(SignalError::Query)?,
            cache: Cache::default(),
            builtin: Builtin::No,
            built: Built::default(),
            scope: SignalScope::All,
            per: None,
            life: None,
            default: None,
            off: false,
            queries: vec![from.to_owned()],
            argument: Some(index),
            profiles: Vec::new(),
            value: None,
        })
    }

    /// The message argument it takes, for one made by [`Self::argument`].
    pub fn argument_index(&self) -> Option<usize> {
        self.argument
    }

    /// A signal with an advanced value (`value(EXPR)`, module docs) on the
    /// lines `query` matches; an empty query: worked out on the events of
    /// the signals it reads (not queryable). Its kind is `kind`, else
    /// `enum` if the value is a text, else `num`.
    pub fn computed(name: &str, kind: Option<SignalKind>, query: &str, value: &str) -> Result<SignalDef, SignalError> {
        let expr = parse_value(value)?;
        let kind = kind.unwrap_or(if expr.gives_text() { SignalKind::Enum } else { SignalKind::Num });
        let recomputed = query.trim().is_empty();
        let mut def = if recomputed {
            if !is_name(name.trim()) {
                return Err(SignalError::Name(format!(
                    "'{}' isn't a name (letters, digits and _, not first a digit)",
                    name.trim()
                )));
            }
            SignalDef { name: name.trim().to_ascii_lowercase(), kind, ..SignalDef::source_time() }
        } else {
            let query = Query::compile(query).map_err(SignalError::Query)?;
            if uses_signals(query.expr()) {
                return Err(SignalError::Query(DslError {
                    msg: "a signal's query can't use other signals (its value can)".into(),
                    pos: 0,
                }));
            }
            SignalDef { name: name.trim().to_ascii_lowercase(), kind, query, ..SignalDef::source_time() }
        };
        def.group = def.name.clone();
        def.builtin = Builtin::No;
        if recomputed {
            def.query = Query::compile(NO_QUERY).expect("valid");
        }
        def.value = Some(Arc::new(ValueSig::own(def.query.clone(), expr, recomputed)));
        def.with_value(Some(value))
    }

    /// The same signal with an advanced value in place of its capture
    /// (`None`: as it is). The groups it reads must be its query's.
    pub fn with_value(mut self, value: Option<&str>) -> Result<SignalDef, SignalError> {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Ok(self) };
        let expr = parse_value(value)?;
        let recomputed = self.value.as_ref().is_some_and(|v| v.recomputed);
        let mut have = Vec::new();
        positive_regexes(self.query.expr(), false, &mut |re| {
            have.extend(re.capture_names().flatten().map(str::to_owned));
        });
        for g in expr.groups() {
            if recomputed {
                return Err(SignalError::Group(format!(
                    "value: ${g} needs a query with that group (this one has none)"
                )));
            }
            if !have.contains(&g) {
                let has = if have.is_empty() { "no named groups".to_owned() } else { have.join(", ") };
                return Err(SignalError::Group(format!("value: no regex captures '{g}' (the query has: {has})")));
            }
        }
        self.value = Some(Arc::new(ValueSig::own(self.query.clone(), expr, recomputed)));
        self.cache = Cache::default();
        self.built = Built::default();
        Ok(self)
    }

    /// Its own advanced value as written, if it has one (not a picked
    /// query's: [`Self::query_values`]).
    pub fn value_source(&self) -> Option<&str> {
        let v = self.value.as_ref().filter(|_| self.queries.is_empty())?;
        v.branches.first()?.expr.as_ref().map(|e| e.source())
    }

    /// Whether its values are worked out (`value(…)`, its own or a picked
    /// query's), not captured.
    pub fn has_value(&self) -> bool {
        self.value.is_some()
    }

    /// The picked queries that feed it with their values (`None`: the
    /// capture), in the order a line several match takes them; empty if
    /// no query gives it a value.
    pub fn query_values(&self) -> Vec<(&str, Option<&str>)> {
        let Some(v) = self.value.as_ref().filter(|_| !self.queries.is_empty()) else { return Vec::new() };
        v.branches.iter().map(|b| (b.from.as_str(), b.expr.as_ref().map(|e| e.source()))).collect()
    }

    /// Lines of `source` more than one of its queries matched, as last
    /// built (the first query's value counts there).
    pub fn overlaps(&self, source: &dyn LogSource) -> u64 {
        let built = self.built.lock().unwrap_or_else(|e| e.into_inner());
        built.as_ref().filter(|b| b.key == source_key(source)).map_or(0, |b| b.overlaps)
    }

    /// Its query as written: empty for a value without one.
    pub fn query_text(&self) -> &str {
        if self.value.as_ref().is_some_and(|v| v.recomputed) { "" } else { self.query.source() }
    }

    /// Whether a filter can use it: not a value worked out from other
    /// signals' events (no query), nor reading one (owner: such signals
    /// aren't queryable).
    pub fn is_queryable(&self) -> bool {
        self.value.as_ref().is_none_or(|v| !v.recomputed && v.inputs.iter().all(|i| i.is_queryable()))
    }

    /// Why its value can't be worked out (a signal it reads isn't defined,
    /// is `filtered`, or reads it back).
    pub fn value_error(&self) -> Option<&str> {
        let v = self.value.as_ref()?;
        v.invalid.as_deref().or(v.broken.as_deref())
    }

    /// The profiles it comes from (empty: not a profile's).
    pub fn profiles(&self) -> &[String] {
        &self.profiles
    }

    /// Marked as coming from these profiles.
    pub fn with_profiles(mut self, profiles: Vec<String>) -> SignalDef {
        self.profiles = profiles;
        self
    }

    /// The same signal with its events from `scope`.
    pub fn with_scope(mut self, scope: SignalScope) -> SignalDef {
        self.scope = scope;
        self
    }

    pub fn scope(&self) -> SignalScope {
        self.scope
    }

    /// The selection queries it comes from; empty for a defined one.
    pub fn queries(&self) -> &[String] {
        &self.queries
    }

    /// The kind its values suggest: `num` if the first ones (up to 64,
    /// within the first 200 000 lines) read as numbers, `time` if they read
    /// as times, else `enum`.
    pub fn infer_kind(&self, source: &dyn LogSource) -> SignalKind {
        let Ok(def) = (SignalDef { kind: SignalKind::Enum, ..self.clone() }).bind(source.schema()) else {
            return SignalKind::Enum;
        };
        let mut texts = Vec::new();
        for line in 0..source.line_count().min(200_000) {
            if let Some(SignalValue::Enum(t)) = def.value(&mut Event::from_source(source, line)) {
                texts.push(t);
                if texts.len() == 64 {
                    break;
                }
            }
        }
        let all = |f: &dyn Fn(&[u8]) -> bool| !texts.is_empty() && texts.iter().all(|t| f(t));
        if all(&|t| parse_num(t).is_some()) {
            SignalKind::Num
        } else if all(&|t| std::str::from_utf8(t).ok().and_then(parse_time).is_some()) {
            SignalKind::Time
        } else {
            SignalKind::Enum
        }
    }

    /// The built-in `@time` of a source that knows its lines' times (DLT's
    /// receive time): every line is an event.
    pub fn source_time() -> SignalDef {
        SignalDef {
            name: "time".into(),
            kind: SignalKind::Time,
            group: "time".into(),
            query: Query::compile("/(?<time>)/").expect("valid"),
            cache: Cache::default(),
            builtin: Builtin::Time,
            built: Built::default(),
            scope: SignalScope::All,
            per: None,
            life: None,
            default: None,
            off: false,
            queries: Vec::new(),
            argument: None,
            profiles: Vec::new(),
            value: None,
        }
    }

    /// The built-in `@line`: the line of its own file each row is (from 1;
    /// a record: its first line), in a view of several files too:
    /// `@line < 526`, `file == b.log AND @line >= 190`.
    pub fn source_line() -> SignalDef {
        SignalDef {
            name: "line".into(),
            kind: SignalKind::Num,
            group: "line".into(),
            query: Query::compile("/(?<line>)/").expect("valid"),
            cache: Cache::default(),
            builtin: Builtin::Line,
            built: Built::default(),
            scope: SignalScope::All,
            per: None,
            life: None,
            default: None,
            off: false,
            queries: Vec::new(),
            argument: None,
            profiles: Vec::new(),
            value: None,
        }
    }

    /// Whether this is the built-in `@line`.
    pub fn is_source_line(&self) -> bool {
        matches!(self.builtin, Builtin::Line)
    }

    /// A lifecycle as a signal (`@boot`): the lifecycle's number for the
    /// line's key; an event where one starts.
    pub fn lifecycle(def: LifecycleDef) -> SignalDef {
        let name = def.name().to_owned();
        let life = Arc::new(def);
        SignalDef {
            group: name.clone(),
            name,
            kind: SignalKind::Num,
            per: Some(life.name().to_owned()),
            life: Some(life.clone()),
            builtin: Builtin::Life(life),
            ..SignalDef::source_time()
        }
    }

    /// A check as a signal (owner, 2026-11-07: checks cascade, "implicit,
    /// a signal with values"): `events` of `source` (rows ascending), bound
    /// to the check's lifecycle `per`, `default` where none set it; the
    /// check's name is `check`.
    pub(crate) fn from_check(
        name: &str,
        check: &str,
        kind: SignalKind,
        source: &dyn LogSource,
        events: Vec<(LineNo, SignalValue)>,
        per: Option<&str>,
        default: Option<SignalValue>,
    ) -> SignalDef {
        SignalDef {
            name: name.to_ascii_lowercase(),
            kind,
            group: check.to_owned(),
            per: per.map(str::to_owned),
            default,
            builtin: Builtin::Check(Arc::new(CheckEvents { key: source_key(source), events })),
            ..SignalDef::source_time()
        }
    }

    /// Whether a check gives it (not saved; the check's result).
    pub fn is_check(&self) -> bool {
        matches!(self.builtin, Builtin::Check(_))
    }

    /// The check that gives it, by name.
    pub fn check_name(&self) -> Option<&str> {
        self.is_check().then_some(self.group.as_str())
    }

    /// Whether this is a built-in the source gives (`@time`, `@uptime`).
    pub fn is_from_source(&self) -> bool {
        matches!(self.builtin, Builtin::Time | Builtin::Line)
    }

    /// Whether its values don't come from its query (a built-in or a
    /// lifecycle).
    pub fn is_builtin(&self) -> bool {
        !matches!(self.builtin, Builtin::No)
    }

    /// The value the source itself gives `line`, for `@time` and `@uptime`.
    pub fn source_value(&self, source: &dyn LogSource, line: LineNo) -> Option<f64> {
        match self.builtin {
            Builtin::Time => source.time(line),
            Builtin::Line => Some(source.line_in_file(line) as f64 + 1.0),
            _ => None,
        }
    }

    /// Seconds `line` of `src` is into its state (`Elapsed`), or before
    /// it ends (`Remaining`), from `series` (this signal's, in `src` or the
    /// whole source `src` belongs to): for a lifecycle, from its first line
    /// to its last own line (none after it); else from the value's last
    /// change to the next ([`Runs`]). None without a time or a state, and
    /// for other views.
    pub fn timing(&self, series: &SignalSeries, src: &dyn LogSource, line: LineNo, view: SignalView) -> Option<f64> {
        if !matches!(view, SignalView::Elapsed | SignalView::Remaining) {
            return None;
        }
        let t = src.time(line)?;
        let row = series.whole_row(src, line)?;
        if self.as_lifecycle().is_some() {
            let (_, life) = series.lifecycles()?.at(row)?;
            return match view {
                SignalView::Remaining if row > life.last => None,
                SignalView::Remaining => Some(life.last_time? - t),
                _ => Some(t - life.first_time?),
            };
        }
        series.runs(src)?.at(row, t, view)
    }

    /// The lifecycle, for one made by [`Self::lifecycle`].
    pub fn as_lifecycle(&self) -> Option<&Arc<LifecycleDef>> {
        match &self.builtin {
            Builtin::Life(l) => Some(l),
            _ => None,
        }
    }

    /// The lifecycle it is bound to (`per(NAME)`), by name.
    pub fn per(&self) -> Option<&str> {
        self.per.as_deref()
    }

    /// Whether `per` names a lifecycle [`Signals`] found.
    pub fn is_linked(&self) -> bool {
        self.per.is_none() || self.life.is_some()
    }

    /// Its state where no event set it.
    pub fn default_value(&self) -> Option<&SignalValue> {
        self.default.as_ref()
    }

    /// The same signal bound to lifecycle `per` (`None`: to none).
    pub fn with_per(mut self, per: Option<&str>) -> SignalDef {
        self.per = per.map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty());
        self.life = None;
        self.cache = Cache::default();
        self
    }

    /// The same signal with a default state (checked against its kind).
    pub fn with_default(mut self, default: Option<&str>) -> Result<SignalDef, SignalError> {
        self.default = match default.map(str::trim).filter(|d| !d.is_empty()) {
            None => None,
            Some(d) => Some(match self.kind {
                SignalKind::Num => parse_num(d.as_bytes())
                    .map(SignalValue::Num)
                    .ok_or_else(|| SignalError::Spec(format!("default '{d}' isn't a number")))?,
                SignalKind::Enum => SignalValue::Enum(d.as_bytes().to_vec()),
                SignalKind::Time => {
                    return Err(SignalError::Spec("a time signal takes no default".into()));
                }
            }),
        };
        Ok(self)
    }

    /// Whether it is on (computed, usable in queries).
    pub fn is_on(&self) -> bool {
        !self.off
    }

    /// The same definition switched on or off.
    pub fn with_on(mut self, on: bool) -> SignalDef {
        self.off = !on;
        self
    }

    /// Parse one spec line (module docs).
    pub fn parse_spec(spec: &str) -> Result<SignalDef, SignalError> {
        if let Some(rest) = spec.trim_start().strip_prefix("off ") {
            return SignalDef::parse_spec(rest).map(|d| d.with_on(false));
        }
        if let Some(rest) = spec.trim_start().strip_prefix("lifecycle ") {
            return LifecycleDef::parse_spec(rest)
                .map(SignalDef::lifecycle)
                .map_err(|e| SignalError::Spec(format!("lifecycle: {}", e.at(rest))));
        }
        let bad = || SignalError::Spec(format!("'{spec}' isn't NAME[(GROUP)][:KIND][:SCOPE]=QUERY"));
        let eq = find_top(spec, '=').ok_or_else(bad)?;
        let (head, query) = (&spec[..eq], &spec[eq + 1..]);
        let (head, options) = match head.split_once(':') {
            Some((h, o)) => (h, SignalOptions::parse(o)?),
            None => (head, SignalOptions::default()),
        };
        let (name, group) = match head.split_once('(') {
            Some((n, g)) => (n, Some(g.trim().strip_suffix(')').ok_or_else(bad)?)),
            None => (head, None),
        };
        if let Some(v) = &options.value {
            if group.is_some() {
                return Err(SignalError::Spec("a signal with a value takes no (GROUP)".into()));
            }
            return options.apply(SignalDef::computed(name, options.kind, query, v)?);
        }
        let def = SignalDef::new(name, options.kind.unwrap_or(SignalKind::Num), query, group)?;
        options.apply(def)
    }

    /// The options a spec line gives this signal, as [`SignalOptions`].
    pub fn options(&self) -> SignalOptions {
        SignalOptions {
            value: self.value_source().map(str::to_owned),
            kind: Some(self.kind),
            scope: Some(self.scope),
            per: self.per.clone(),
            default: self.default.as_ref().map(|d| d.to_string()),
        }
    }

    /// Whether `other` uses the same collected events (a copy of this
    /// definition, or one that took them over: [`Signals::adopt_caches`]).
    pub fn shares_events_with(&self, other: &SignalDef) -> bool {
        Arc::ptr_eq(&self.cache, &other.cache)
    }

    /// What its events depend on: two definitions with the same key collect
    /// the same events from a file. `None` for built-in signals.
    fn events_key(&self) -> Option<String> {
        (matches!(self.builtin, Builtin::No) && self.value.is_none())
            .then(|| format!("{}|{}|{:?}|{}", self.kind.as_str(), self.group, self.argument, self.query.source()))
    }

    /// The spec line [`Self::parse_spec`] reads back.
    pub fn spec(&self) -> String {
        let off = if self.off { "off " } else { "" };
        match &self.builtin {
            Builtin::Time => return "time:time (the file's own time)".into(),
            Builtin::Line => return "line:num (the line in its own file)".into(),
            Builtin::Life(l) => return format!("{off}lifecycle {}", l.spec()),
            Builtin::Check(_) => return format!("{}:{} (a check's result)", self.name, self.kind.as_str()),
            Builtin::No => {}
        }
        let scope = if self.scope == SignalScope::Filtered { ":filtered" } else { "" };
        let per = self.per.as_ref().map(|p| format!(":per({p})")).unwrap_or_default();
        let default = self.default.as_ref().map(|d| format!(":default({d})")).unwrap_or_default();
        // With its options: a tab compares specs to see what changed.
        if let Some(i) = self.argument {
            let (name, kind, query) = (&self.name, self.kind.as_str(), self.query.source());
            return format!("{name}:{kind}{scope}{per}{default} = argument {i} of {query}");
        }
        let group = if self.group == self.name { String::new() } else { format!("({})", self.group) };
        let value = self.value_source().map(|v| format!(":value({v})")).unwrap_or_default();
        let mut out = format!(
            "{off}{}{group}:{}{scope}{per}{default}{value}={}",
            self.name,
            self.kind.as_str(),
            self.query_text()
        );
        // Its picked queries' values: not read back, but a change shows.
        let values: Vec<String> = self
            .query_values()
            .iter()
            .map(|(q, v)| format!("{q}: {}", v.map_or("its capture".to_owned(), |v| format!("value({v})"))))
            .collect();
        if !values.is_empty() {
            out += &format!(" (values: {})", values.join("; "));
        }
        out
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> SignalKind {
        self.kind
    }

    pub fn group(&self) -> &str {
        &self.group
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    /// The definition with its query bound to `schema` (see [`Query::bind`]).
    /// `bookmark` is refused here, when the signal is used, not when it is
    /// read (`lifecycle::NO_BOOKMARKS`).
    pub fn bind(&self, schema: &[FieldDef]) -> Result<SignalDef, DslError> {
        if self.value.as_ref().is_some_and(|v| v.recomputed) {
            return Ok(self.clone());
        }
        if self.query.uses_bookmarks() {
            let pos = self.query.source().to_ascii_lowercase().find("bookmark").unwrap_or(0);
            return Err(DslError { msg: crate::lifecycle::NO_BOOKMARKS.into(), pos });
        }
        Ok(SignalDef { query: self.query.clone().bind(schema)?, ..self.clone() })
    }

    /// The value row `ev` carries, if any.
    pub fn value(&self, ev: &mut Event<'_>) -> Option<SignalValue> {
        match self.builtin {
            Builtin::Time => return ev.source()?.time(ev.line()).map(SignalValue::Num),
            Builtin::Line => {
                let src = ev.source()?;
                return Some(SignalValue::Num(src.line_in_file(ev.line()) as f64 + 1.0));
            }
            // Known from the whole source only.
            Builtin::Life(_) | Builtin::Check(_) => return None,
            Builtin::No if self.value.is_some() => return None,
            Builtin::No => {}
        }
        // A query that is only the capturing regex matches when it captures.
        let only_regex = self.argument.is_none() && matches!(self.query.expr(), Expr::Cond(Cond::RawMatch(_)));
        if !only_regex && !self.query.matches_event(ev) {
            return None;
        }
        self.value_of_hit(ev)
    }

    /// Its value on a line its query keeps (found by a scan of the prepared
    /// query: matching it again here would miss what a window or first(…)
    /// keeps, which only the prepared query knows).
    fn value_of_hit(&self, ev: &mut Event<'_>) -> Option<SignalValue> {
        if !matches!(self.builtin, Builtin::No) || self.value.is_some() {
            return self.value(ev);
        }
        if let Some(index) = self.argument {
            return match (ev.source()?.argument(ev.line(), index)?, self.kind) {
                (SignalValue::Num(n), SignalKind::Enum) => Some(SignalValue::Enum(n.to_string().into_bytes())),
                (SignalValue::Enum(t), SignalKind::Num | SignalKind::Time) => self.read(&t),
                (v, _) => Some(v),
            };
        }
        let text = capture(self.query.expr(), &self.group, ev)?;
        self.read(&text)
    }

    /// A captured text as this signal's value.
    fn read(&self, text: &[u8]) -> Option<SignalValue> {
        match self.kind {
            SignalKind::Num => parse_num(text).map(SignalValue::Num),
            SignalKind::Enum => Some(SignalValue::Enum(text.to_vec())),
            SignalKind::Time => std::str::from_utf8(text).ok().and_then(parse_time).map(SignalValue::Num),
        }
    }

    /// A value of this signal for display: times as dates and clock times.
    pub fn format(&self, v: ValueRef<'_>) -> String {
        match (v, self.kind) {
            (ValueRef::Num(t), SignalKind::Time) => format_time(t, 6),
            (ValueRef::Num(n), _) => n.to_string(),
            (ValueRef::Enum(t), _) => String::from_utf8_lossy(t).into_owned(),
        }
    }

    /// A lifecycle's or a check's events in `source`, per file (`life`:
    /// the lifecycles), built once for them ([`Built`]).
    fn built_parts(&self, source: &dyn LogSource, life: Option<&Arc<Lifecycles>>) -> Vec<Part> {
        let key = source_key(source);
        let mut built = self.built.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = built.as_ref().filter(|b| b.key == key && same_life(b, life)) {
            return b.parts.clone();
        }
        let mut parts = Vec::new();
        match &self.builtin {
            // Events where lifecycles start, per file.
            Builtin::Life(_) => {
                let lifes = life.expect("a lifecycle is bound to itself");
                for (first, n, key) in leaves(source) {
                    let lives: Vec<_> =
                        lifes.lives.iter().filter(|l| l.first >= first && l.first < first + n).collect();
                    let rows = lives.iter().map(|l| l.first - first).collect();
                    let nums = lives.iter().map(|l| f64::from(l.number)).collect();
                    let ev = Events::numbers(rows, nums, SignalKind::Num);
                    parts.push((first, key, Arc::new(ev)));
                }
            }
            // The check's occurrences, per file; none in another source.
            Builtin::Check(c) => {
                let mine = c.key == key;
                for (first, n, key) in leaves(source) {
                    let found: Vec<(LineNo, SignalValue)> = if mine {
                        let a = c.events.partition_point(|e| e.0 < first);
                        let b = c.events.partition_point(|e| e.0 < first + n);
                        c.events[a..b].iter().map(|(r, v)| (r - first, v.clone())).collect()
                    } else {
                        Vec::new()
                    };
                    parts.push((first, key, Arc::new(Events::build(found, self.kind))));
                }
            }
            Builtin::No | Builtin::Time | Builtin::Line => unreachable!("not built in"),
        }
        *built = Some(BuiltParts { key, life: life.cloned(), parts: parts.clone(), overlaps: 0 });
        parts
    }

    /// The signal's events in `source`, one pass per file on first use,
    /// then from the cache this definition (and every copy of it) keeps.
    pub fn series(&self, source: &dyn LogSource, progress: &Progress) -> crate::Result<SignalSeries> {
        let mut parts = Vec::new();
        let life = match &self.life {
            Some(l) => Some(l.lifecycles(source, progress)?),
            None => None,
        };
        let default = self.default.clone();
        match &self.builtin {
            // Every line is an event: the source answers directly.
            Builtin::Time | Builtin::Line => {
                return Ok(SignalSeries {
                    key: source_key(source),
                    parts,
                    life: None,
                    default: None,
                    runs: Default::default(),
                });
            }
            // Events where lifecycles start, or the check's occurrences.
            Builtin::Life(_) | Builtin::Check(_) => {
                let parts = self.built_parts(source, life.as_ref());
                let default = if matches!(self.builtin, Builtin::Check(_)) { default } else { None };
                return Ok(SignalSeries { key: source_key(source), parts, life, default, runs: Default::default() });
            }
            Builtin::No => {}
        }
        if let Some(v) = &self.value {
            return self.value_series(v, source, progress, life);
        }
        match source.parts() {
            Some(ps) => {
                for p in ps {
                    let src = p.source.as_ref();
                    parts.push((p.first, source_key(src), self.events(src, progress)?));
                }
            }
            None => parts.push((0, source_key(source), self.events(source, progress)?)),
        }
        Ok(SignalSeries { key: source_key(source), parts, life, default, runs: Default::default() })
    }

    /// Why it has no series on `source` and won't get one: the lifecycle
    /// it is, or is `per`, wasn't found (a UI then stops waiting for it).
    pub fn failed(&self, source: &dyn LogSource) -> Option<String> {
        if let Some(why) = self.value_error() {
            return Some(why.to_owned());
        }
        let l = self.as_lifecycle().or(self.life.as_ref())?;
        let e = l.done(source)?.err()?;
        Some(if self.as_lifecycle().is_some() { e } else { format!("its lifecycle @{}: {e}", l.name()) })
    }

    /// The series if every file's events are cached already (a UI can
    /// show values without waiting).
    pub fn cached_series(&self, source: &dyn LogSource) -> Option<SignalSeries> {
        let life = match &self.life {
            Some(l) => Some(l.cached(source)?),
            None => None,
        };
        if matches!(self.builtin, Builtin::Life(_) | Builtin::Check(_)) {
            return self.series(source, &Progress::new()).ok();
        }
        if self.value.is_some() {
            let parts = self.built_value(source_key(source), life.as_ref())?;
            let (key, default) = (source_key(source), self.default.clone());
            return Some(SignalSeries { key, parts, life, default, runs: Default::default() });
        }
        let parts = leaves(source)
            .into_iter()
            .map(|(first, _, key)| self.cached(key).map(|ev| (first, key, ev)))
            .collect::<Option<Vec<_>>>()?;
        Some(SignalSeries {
            key: source_key(source),
            parts,
            life,
            default: self.default.clone(),
            runs: Default::default(),
        })
    }

    /// Progress units [`Self::series`] still has to do on `source`.
    pub(crate) fn series_work(&self, source: &dyn LogSource) -> u64 {
        if !matches!(self.builtin, Builtin::No) || self.value.is_some() {
            return 0;
        }
        match source.parts() {
            Some(ps) => ps.iter().map(|p| self.series_work(p.source.as_ref())).sum(),
            None if self.cached(source_key(source)).is_some() => 0,
            None => {
                self.bind(source.schema()).map_or(0, |d| crate::engine::search::work(source, &Filter::Query(d.query)))
            }
        }
    }

    /// An advanced value's events as built for `key` and `life`, if they are.
    fn built_value(&self, key: (usize, LineNo), life: Option<&Arc<Lifecycles>>) -> Option<Vec<Part>> {
        let built = self.built.lock().unwrap_or_else(|e| e.into_inner());
        built.as_ref().filter(|b| b.key == key && same_life(b, life)).map(|b| b.parts.clone())
    }

    /// An advanced value's events in `source`: the rows its query matches
    /// (none: its inputs' events), each line's groups and inputs read in
    /// parallel, then the values worked out, in row order when it reads
    /// its own state. Built once per source and lifecycles ([`Built`]).
    fn value_series(
        &self,
        v: &ValueSig,
        source: &dyn LogSource,
        progress: &Progress,
        life: Option<Arc<Lifecycles>>,
    ) -> crate::Result<SignalSeries> {
        if let Some(why) = self.value_error() {
            return Err(crate::Error::Format(format!("@{}: {why}", self.name)));
        }
        let key = source_key(source);
        let series = |parts| SignalSeries {
            key,
            parts,
            life: life.clone(),
            default: self.default.clone(),
            runs: Default::default(),
        };
        if let Some(parts) = self.built_value(key, life.as_ref()) {
            return Ok(series(parts));
        }
        let reads = v.reads();
        let mut inputs: Vec<(&SignalDef, SignalSeries)> = Vec::new();
        for d in &v.inputs {
            let s = d.series(source, progress)?;
            if reads.iter().any(|(n, view)| *n == d.name && *view != SignalView::State) && d.as_lifecycle().is_none() {
                s.runs(source);
            }
            inputs.push((d, s));
        }
        // The rows and the branch whose value each takes: the first query
        // that matches it.
        let mut overlaps: Vec<LineNo> = Vec::new();
        let (hits, queries): (Vec<(LineNo, usize)>, Vec<Option<Query>>) = if v.recomputed {
            let mut rows: Vec<LineNo> = inputs.iter().flat_map(|(_, s)| s.iter().map(|(r, _)| r)).collect();
            rows.sort_unstable();
            rows.dedup();
            (rows.into_iter().map(|r| (r, 0)).collect(), vec![None])
        } else {
            let mut hits = Vec::new();
            let mut queries = Vec::new();
            for (i, b) in v.branches.iter().enumerate() {
                if b.query.uses_bookmarks() {
                    let msg = crate::lifecycle::NO_BOOKMARKS.into();
                    return Err(crate::Error::Query(DslError { msg, pos: 0 }));
                }
                let q = b.query.clone().bind(source.schema())?;
                let prepared = Filter::Query(q.clone()).prepare(source, progress)?;
                hits.extend(scan(source, &prepared, progress)?.into_iter().map(|r| (r, i)));
                queries.push(Some(q));
            }
            if v.branches.len() > 1 {
                hits.sort_unstable();
                overlaps = hits.windows(2).filter(|w| w[0].0 == w[1].0).map(|w| w[0].0).collect::<Vec<_>>();
                overlaps.dedup();
                hits.dedup_by_key(|h| h.0);
            }
            (hits, queries)
        };
        let overlaps = overlaps.len() as u64;
        // What each line reads: its branch's groups (or the capture) and
        // the inputs' states there.
        let read = |&(r, b): &(LineNo, usize)| -> OnLine {
            let mut ev = Event::from_source(source, r);
            let query = queries[b].as_ref();
            let (groups, captured) = match &v.branches[b].expr {
                Some(e) => {
                    let groups =
                        e.groups().into_iter().map(|g| (g.clone(), query.and_then(|q| capture(q.expr(), &g, &mut ev))));
                    (groups.collect(), None)
                }
                None => (Vec::new(), query.and_then(|q| capture(q.expr(), &self.group, &mut ev))),
            };
            let signals = reads
                .iter()
                .filter(|(n, _)| *n != self.name)
                .map(|(n, view)| {
                    let got = inputs.iter().find(|(d, _)| d.name == *n).and_then(|(d, s)| match view {
                        SignalView::State if d.is_from_source() => d.source_value(source, r).map(Val::Num),
                        SignalView::State => s.state_at(r).map(|(_, v)| Val::from(v)),
                        _ => d.timing(s, source, r, *view).map(Val::Num),
                    });
                    (n.clone(), *view, got)
                })
                .collect();
            OnLine { own_name: &self.name, groups, signals, own: None, branch: b, captured }
        };
        let value_of = |line: &OnLine| -> Option<SignalValue> {
            match &v.branches[line.branch].expr {
                Some(e) => e.eval(line).and_then(|x| self.of_val(x)),
                None => line.captured.as_deref().and_then(|t| self.read(t)),
            }
        };
        let own_reads = reads.iter().any(|(n, _)| *n == self.name);
        let found: Vec<(LineNo, SignalValue)> = if own_reads {
            // Its own state before each line: worked out in row order.
            let lines: Vec<OnLine> = hits.par_iter().map(read).collect();
            let files: Vec<LineNo> = leaves(source).iter().map(|l| l.0).collect();
            let run = |r: LineNo| match life.as_ref().and_then(|l| l.at(r)) {
                Some((i, _)) => (1, i as LineNo),
                None => (0, files.partition_point(|&f| f <= r) as LineNo),
            };
            let default = self.default.as_ref().map(|d| Val::from(d.as_ref()));
            let mut last: Option<(LineNo, Val)> = None;
            let mut out = Vec::new();
            for (&(r, _), mut line) in hits.iter().zip(lines) {
                line.own = match &last {
                    Some((p, v)) if run(*p) == run(r) => Some(v.clone()),
                    _ => default.clone(),
                };
                if let Some(val) = value_of(&line) {
                    last = Some((r, Val::from(val.as_ref())));
                    out.push((r, val));
                }
            }
            out
        } else {
            hits.par_iter().filter_map(|h| value_of(&read(h)).map(|x| (h.0, x))).collect()
        };
        if progress.is_cancelled() {
            return Err(crate::Error::Cancelled);
        }
        let mut parts = Vec::new();
        let mut at = 0;
        for (first, n, k) in leaves(source) {
            let end = at + found[at..].partition_point(|(r, _)| *r < first + n);
            let mine = found[at..end].iter().map(|(r, v)| (r - first, v.clone())).collect();
            parts.push((first, k, Arc::new(Events::build(mine, self.kind))));
            at = end;
        }
        let mut built = self.built.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = built.as_ref().filter(|b| b.key == key && same_life(b, life.as_ref())) {
            return Ok(series(b.parts.clone()));
        }
        *built = Some(BuiltParts { key, life: life.clone(), parts: parts.clone(), overlaps });
        Ok(series(parts))
    }

    /// A worked-out value as this signal's.
    fn of_val(&self, v: Val) -> Option<SignalValue> {
        match (v, self.kind) {
            (Val::Num(n), SignalKind::Enum) => Some(SignalValue::Enum(n.to_string().into_bytes())),
            (Val::Num(n), _) => Some(SignalValue::Num(n)),
            (Val::Text(t), _) => self.read(&t),
        }
    }

    fn cached(&self, key: (usize, LineNo)) -> Option<Arc<Events>> {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.iter().find(|(k, _)| *k == key).map(|(_, ev)| ev.clone())
    }

    /// One file's events (a source without parts).
    fn events(&self, source: &dyn LogSource, progress: &Progress) -> crate::Result<Arc<Events>> {
        let key = source_key(source);
        if let Some(ev) = self.cached(key) {
            return Ok(ev);
        }
        // Built without holding the lock: a scan runs on the thread pool.
        let def = self.bind(source.schema())?;
        // Only the capturing regex (the usual case, a timestamp on every
        // line): scan for it as a plain regex, then capture once per hit
        // without allocating.
        let only = match def.query.expr() {
            Expr::Cond(Cond::RawMatch(re)) => {
                Some((re, re.capture_names().position(|n| n == Some(def.group.as_str()))))
            }
            _ => None,
        };
        let filter = match only {
            Some((re, _)) => Filter::Regex(Matcher::from_regex(re.clone())),
            // Prepared: a window's spans, first(…)'s lines (review
            // 2026-12-19: unprepared, they kept no line).
            None => Filter::Query(def.query.clone()).prepare(source, progress)?,
        };
        let rows = scan(source, &filter, progress)?;
        let values = rows.par_iter().map_init(
            || only.map(|(re, _)| re.capture_locations()),
            |locs, &r| match (only, locs) {
                (Some((re, group)), Some(locs)) => {
                    let line = source.raw_bytes(r)?;
                    re.captures_read(locs, &line)?;
                    let (s, e) = locs.get(group?)?;
                    def.read(&line[s..e]).map(|v| (r, v))
                }
                _ => def.value_of_hit(&mut Event::from_source(source, r)).map(|v| (r, v)),
            },
        );
        // Numbers straight into two arrays: millions of events (a timestamp
        // per line) must not go through a list of enums first. `filter_map`,
        // not rayon's `flatten`: that makes a parallel iterator per item
        // (several times slower here).
        let ev = match self.kind {
            SignalKind::Enum => Events::build(values.filter_map(|v| v).collect(), self.kind),
            _ => {
                let (rows, nums): (Vec<LineNo>, Vec<f64>) = values
                    .filter_map(|v| v)
                    .map(|(r, v)| (r, if let SignalValue::Num(n) = v { n } else { f64::NAN }))
                    .unzip();
                Events::numbers(rows, nums, self.kind)
            }
        };
        Ok(self.store(key, ev))
    }

    /// Keep `ev` as this definition's events in the file `key` (the ones
    /// kept already, if another thread was first).
    fn store(&self, key: (usize, LineNo), ev: Events) -> Arc<Events> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, kept)) = cache.iter().find(|(k, _)| *k == key) {
            return kept.clone();
        }
        if cache.len() >= CACHED_FILES {
            cache.remove(0);
        }
        let ev = Arc::new(ev);
        cache.push((key, ev.clone()));
        ev
    }
}

/// The signals a tab defines, by unique name.
#[derive(Debug, Clone, Default)]
pub struct Signals(Vec<Arc<SignalDef>>);

impl Signals {
    pub fn get(&self, name: &str) -> Option<&Arc<SignalDef>> {
        self.0.iter().find(|d| d.name.eq_ignore_ascii_case(name))
    }

    /// Add `def`, replacing a signal of the same name.
    pub fn set(&mut self, def: SignalDef) {
        match self.0.iter_mut().find(|d| d.name == def.name) {
            Some(d) => *d = Arc::new(def),
            None => self.0.push(Arc::new(def)),
        }
        self.link();
    }

    /// Give lifecycles the signals they use and bound signals their
    /// lifecycle (by name). Only what changed is replaced, so caches stay.
    fn link(&mut self) {
        let snapshot = self.clone();
        for d in &mut self.0 {
            if let Builtin::Life(l) = &d.builtin {
                let linked = l.linked(&snapshot);
                if !linked.same_links(l) {
                    let l = Arc::new(linked);
                    let mut new = (**d).clone();
                    new.builtin = Builtin::Life(l.clone());
                    new.life = Some(l);
                    *d = Arc::new(new);
                }
            }
        }
        let lifes: Vec<Arc<LifecycleDef>> = self.0.iter().filter_map(|d| d.as_lifecycle().cloned()).collect();
        for d in &mut self.0 {
            if matches!(d.builtin, Builtin::Life(_)) {
                continue;
            }
            let want = d.per.as_ref().and_then(|p| lifes.iter().find(|l| l.name() == p.as_str())).cloned();
            let same = match (&want, &d.life) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let mut new = (**d).clone();
                new.life = want;
                *d = Arc::new(new);
            }
        }
        self.link_values();
    }

    /// Give each signal with a value the signals it reads, as they are
    /// now; one whose input changed is replaced (built again). Repeated
    /// until nothing changes: an input replaced replaces its readers.
    fn link_values(&mut self) {
        if self.0.iter().all(|d| d.value.is_none()) {
            return;
        }
        let circles = value_cycles(&self.0);
        for _ in 0..=self.0.len() {
            let mut changed = false;
            for i in 0..self.0.len() {
                let Some(v) = self.0[i].value.clone() else { continue };
                let name = self.0[i].name.clone();
                let mut inputs = Vec::new();
                let mut broken = circles.get(&name).cloned();
                // A counter without a start: every value reads its own state,
                // which nothing sets first, so it never gets one.
                if broken.is_none()
                    && self.0[i].default.is_none()
                    && v.branches.iter().all(|b| b.expr.as_ref().is_some_and(|e| e.signals().contains(&name)))
                {
                    broken = Some(format!(
                        "its value reads its own '@{name}', which has no state before its first value: give it a \
                         default (default(0)), or it never gets one"
                    ));
                }
                for s in v.signals().into_iter().filter(|s| *s != name) {
                    if broken.is_some() {
                        break;
                    }
                    match self.get(&s) {
                        None => broken = Some(format!("its value reads '@{s}', which isn't defined (or is off)")),
                        Some(d) if d.scope == SignalScope::Filtered => {
                            broken = Some(format!(
                                "its value reads '@{s}', which takes its events from the filtered lines only (make \
                                 it 'all')"
                            ))
                        }
                        Some(d) => inputs.push(d.clone()),
                    }
                }
                if broken.is_some() {
                    inputs.clear();
                }
                let same = broken == v.broken
                    && inputs.len() == v.inputs.len()
                    && inputs.iter().zip(&v.inputs).all(|(a, b)| Arc::ptr_eq(a, b));
                if same {
                    continue;
                }
                let mut new = (*self.0[i]).clone();
                new.value = Some(Arc::new(ValueSig {
                    branches: v.branches.clone(),
                    recomputed: v.recomputed,
                    inputs,
                    broken,
                    invalid: v.invalid.clone(),
                }));
                new.built = Built::default();
                self.0[i] = Arc::new(new);
                changed = true;
            }
            if !changed {
                break;
            }
        }
    }

    /// These signals plus the built-ins `@time` and `@uptime` when `source`
    /// knows its lines' times and uptimes (unless a signal has the name).
    pub fn for_source(&self, source: &dyn LogSource) -> Signals {
        let mut s = self.clone();
        let some = source.line_count() > 0;
        if some && source.has_time() && s.get("time").is_none() {
            s.0.insert(0, Arc::new(SignalDef::source_time()));
        }
        if some && s.get("line").is_none() {
            let at = usize::from(s.get("time").is_some_and(|t| t.is_from_source()));
            s.0.insert(at, Arc::new(SignalDef::source_line()));
        }
        s.link();
        s
    }

    /// What these signals are, as text: equal fingerprints mean the same
    /// definitions (spec, the selection queries each comes from, a
    /// lifecycle's library queries as resolved), whatever their caches
    /// hold. A tab built again from the same ones keeps what it had (owner,
    /// 2026-11-10: a Selection change that makes no signal left the checks
    /// out of date).
    pub fn fingerprint(&self) -> String {
        let mut out = String::new();
        for d in &self.0 {
            out += &d.spec();
            out += &format!(" {:?}", d.queries);
            if let Builtin::Life(l) = &d.builtin {
                out += &format!(" {:?}", l.sources());
            }
            out.push('\n');
        }
        out
    }

    /// Take over what `old` collected: a definition that collects the same
    /// events as one of `old` (same kind, group, argument and query,
    /// whatever its name, scope or default) shares its cache. A tab's
    /// signals built again (a FIBEX argument or a Selection query added)
    /// then collect only what is new.
    pub fn adopt_caches(&mut self, old: &Signals) {
        let caches: std::collections::HashMap<String, &Cache> =
            old.0.iter().filter_map(|d| Some((d.events_key()?, &d.cache))).collect();
        let mut changed = false;
        for d in &mut self.0 {
            let Some(cache) = d.events_key().and_then(|k| caches.get(&k).copied()) else { continue };
            if !Arc::ptr_eq(&d.cache, cache) {
                let mut new = (**d).clone();
                new.cache = cache.clone();
                *d = Arc::new(new);
                changed = true;
            }
        }
        if changed {
            self.link();
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.0.retain(|d| !d.name.eq_ignore_ascii_case(name));
        self.link();
    }

    /// Expand the library queries the lifecycles use with `lib`; the
    /// errors (a query not loaded), one per lifecycle.
    pub fn resolve_lifecycles(&mut self, lib: &crate::pack::Library) -> Vec<String> {
        let mut errors = Vec::new();
        for d in &mut self.0 {
            let Builtin::Life(l) = &d.builtin else { continue };
            match l.resolved(lib) {
                Ok(r) => {
                    let r = Arc::new(r);
                    let mut new = (**d).clone();
                    new.builtin = Builtin::Life(r.clone());
                    new.life = Some(r);
                    *d = Arc::new(new);
                }
                Err(e) => errors.push(format!("lifecycle '{}': {e}", l.name())),
            }
        }
        self.link();
        errors
    }

    /// Only those switched on, linked among themselves.
    pub fn on(&self) -> Signals {
        let mut s = Signals(self.0.iter().filter(|d| d.is_on()).cloned().collect());
        s.link();
        s
    }

    /// The lifecycles defined.
    pub fn lifecycles(&self) -> impl Iterator<Item = &Arc<LifecycleDef>> {
        self.0.iter().filter_map(|d| d.as_lifecycle())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<SignalDef>> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl crate::saved::SpecList for Signals {
    type Item = SignalDef;
    fn header() -> &'static str {
        "# nerka signals: [off] NAME[(GROUP)][:KIND][:SCOPE][:per(LIFECYCLE)][:default(VALUE)][:value(EXPR)]=QUERY \
         or [off] lifecycle NAME: CLAUSES, one per line"
    }
    fn parse_item(line: &str) -> Result<SignalDef, String> {
        SignalDef::parse_spec(line).map_err(|e| e.to_string())
    }
    fn item_name(item: &SignalDef) -> &str {
        item.name()
    }
    fn get_item(&self, name: &str) -> Option<SignalDef> {
        self.get(name).map(|d| (**d).clone())
    }
    fn set_item(&mut self, item: SignalDef) {
        self.set(item);
    }
    fn remove_item(&mut self, name: &str) {
        self.remove(name);
    }
    /// The signals the user defined: not from queries, the source or checks.
    fn saved(&self) -> Vec<(String, String)> {
        (self.iter())
            .filter(|d| !d.is_from_source() && !d.is_check() && d.queries.is_empty())
            .map(|d| (d.name().to_owned(), d.spec()))
            .collect()
    }
}

/// A picked query as a source of signals: its name, its NFD (parents and
/// parameters expanded) and the options its pack gives its named groups
/// (`signals:`).
#[derive(Clone)]
pub struct QueryPart<'a> {
    pub name: &'a str,
    pub nfd: &'a str,
    pub pins: &'a [(String, SignalOptions)],
}

/// The signals the named groups of picked queries give: one per group
/// name, its query the OR of every query that has the group (a line takes
/// the value from the one that matched). Its options are `chosen`'s (the
/// tab's) over the pack's (`signals:`); a kind given by neither is what the
/// values in `source` suggest ([`SignalDef::infer_kind`]). Queries that
/// don't compile give nothing; options that don't fit (a default that isn't
/// a number) are left out.
pub fn query_signals(
    parts: &[QueryPart<'_>],
    source: &dyn LogSource,
    chosen: &dyn Fn(&str) -> Option<SignalOptions>,
) -> Vec<SignalDef> {
    /// A signal's name and the picked queries that feed it.
    struct Group {
        name: String,
        queries: Vec<String>,
        nfds: Vec<String>,
        /// Each query's own value (owner: a value belongs to its query).
        values: Vec<Option<String>>,
        /// The other options, of the signal (the first query's win).
        pin: SignalOptions,
    }
    let mut groups: Vec<Group> = Vec::new();
    for p in parts {
        let Ok(q) = Query::compile(p.nfd) else { continue };
        let mut names: Vec<String> = Vec::new();
        positive_regexes(q.expr(), false, &mut |re| {
            for g in re.capture_names().flatten() {
                if !names.iter().any(|n| n == g) {
                    names.push(g.to_owned());
                }
            }
        });
        // A query feeds a signal with a value without capturing its name.
        for (g, _) in p.pins.iter().filter(|(_, o)| o.value.is_some()) {
            if !names.iter().any(|n| n == g) {
                names.push(g.clone());
            }
        }
        for g in names.into_iter().filter(|g| is_name(g)) {
            let mut pin = p.pins.iter().find(|(x, _)| *x == g).map(|(_, o)| o.clone()).unwrap_or_default();
            let value = pin.value.take();
            match groups.iter_mut().find(|e| e.name == g) {
                Some(e) if !e.nfds.iter().any(|n| n == p.nfd) => {
                    e.queries.push(p.name.to_owned());
                    e.nfds.push(p.nfd.to_owned());
                    e.values.push(value);
                    e.pin = e.pin.over(&pin);
                }
                Some(_) => {}
                None => groups.push(Group {
                    name: g,
                    queries: vec![p.name.to_owned()],
                    nfds: vec![p.nfd.to_owned()],
                    values: vec![value],
                    pin,
                }),
            }
        }
    }
    let or = |nfds: &[&String]| {
        if nfds.len() == 1 {
            nfds[0].clone()
        } else {
            nfds.iter().map(|n| format!("({n})")).collect::<Vec<_>>().join(" OR ")
        }
    };
    groups
        .into_iter()
        .filter_map(|g| {
            let all: Vec<&String> = g.nfds.iter().collect();
            let captures: Vec<&String> =
                g.nfds.iter().zip(&g.values).filter(|(_, v)| v.is_none()).map(|(n, _)| n).collect();
            let valued = captures.len() < all.len();
            let mut def = if valued {
                let query = Query::compile(&or(&all)).ok().filter(|q| !uses_signals(q.expr()))?;
                let mut branches = Vec::new();
                let mut invalid = None;
                for ((from, nfd), value) in g.queries.iter().zip(&g.nfds).zip(&g.values) {
                    let q = Query::compile(nfd).ok()?;
                    let expr = match value.as_deref().map(ValueExpr::parse) {
                        None => None,
                        Some(Ok(e)) => {
                            let mut have = Vec::new();
                            positive_regexes(q.expr(), false, &mut |re| {
                                have.extend(re.capture_names().flatten().map(str::to_owned));
                            });
                            if let Some(x) = e.groups().into_iter().find(|x| !have.contains(x)) {
                                invalid.get_or_insert(format!("the value of {from}: no regex captures '{x}'"));
                            }
                            Some(e)
                        }
                        Some(Err(e)) => {
                            invalid.get_or_insert(format!("the value of {from}: {} (at {})", e.msg, e.pos + 1));
                            None
                        }
                    };
                    branches.push(Branch { from: from.clone(), query: q, expr });
                }
                let value = ValueSig { branches, recomputed: false, inputs: Vec::new(), broken: None, invalid };
                let name = g.name.to_ascii_lowercase();
                SignalDef {
                    group: g.name.clone(),
                    name,
                    kind: SignalKind::Enum,
                    query,
                    builtin: Builtin::No,
                    value: Some(Arc::new(value)),
                    ..SignalDef::source_time()
                }
            } else {
                SignalDef::new(&g.name, SignalKind::Enum, &or(&all), Some(&g.name)).ok()?
            };
            def.queries = g.queries;
            let options = chosen(&def.name).unwrap_or_default().over(&g.pin);
            let texts = g.values.iter().flatten().filter_map(|v| ValueExpr::parse(v).ok()).any(|e| e.gives_text());
            def.kind = match options.kind {
                Some(k) => k,
                None if texts => SignalKind::Enum,
                None if valued && captures.is_empty() => SignalKind::Num,
                // From the values the queries without one capture.
                None if valued => SignalDef::new(&g.name, SignalKind::Enum, &or(&captures), Some(&g.name))
                    .map_or(SignalKind::Enum, |d| d.infer_kind(source)),
                None => def.infer_kind(source),
            };
            // A default that doesn't fit the kind is left out, not the signal.
            let without_default = SignalOptions { default: None, ..options.clone() };
            options.apply(def.clone()).or_else(|_| without_default.apply(def)).ok()
        })
        .collect()
}

/// What a tab's lines are timed by, for plots and time comparisons.
#[derive(Debug, Clone)]
pub enum Clock {
    /// The source's own time (DLT's receive time).
    Source,
    /// A `time` signal the tab captures: its state at each line.
    Signal(Arc<SignalDef>),
    /// No time: line numbers.
    Lines,
}

impl Clock {
    /// The source's own time if it has one, else the tab's first `time`
    /// signal, else line numbers.
    ///
    /// A `time` signal known to have no events in `source` (its events are
    /// collected and there are none: its regex doesn't fit the file) is
    /// skipped, so it can't leave every line without a time.
    pub fn of(source: &dyn LogSource, signals: &Signals) -> Clock {
        if source.has_time() {
            return Clock::Source;
        }
        let usable = |d: &&Arc<SignalDef>| {
            d.kind() == SignalKind::Time
                && !d.is_from_source()
                && !d.cached_series(source).is_some_and(|s| s.is_empty())
        };
        match signals.iter().find(usable) {
            Some(d) => Clock::Signal(d.clone()),
            None => Clock::Lines,
        }
    }

    /// What the lines are timed by, for a UI: "@t", "the file's time" or
    /// "line numbers".
    pub fn describe(&self) -> String {
        match self {
            Clock::Source => "the file's time".into(),
            Clock::Signal(d) => format!("@{}", d.name()),
            Clock::Lines => "line numbers".into(),
        }
    }

    pub fn is_time(&self) -> bool {
        !matches!(self, Clock::Lines)
    }

    /// The x of `row`: its time in seconds, or its line number. `series` is
    /// the clock signal's (for [`Clock::Signal`]).
    pub fn at(&self, source: &dyn LogSource, series: Option<&SignalSeries>, row: LineNo) -> Option<f64> {
        match self {
            Clock::Source => source.time(row),
            Clock::Signal(_) => match series?.state(row)?.1 {
                ValueRef::Num(t) => Some(t),
                ValueRef::Enum(_) => None,
            },
            Clock::Lines => Some(row as f64),
        }
    }
}

pub(crate) fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// `(first line, line count, cache key)` of each file of `source`.
fn leaves(source: &dyn LogSource) -> Vec<(LineNo, LineNo, (usize, LineNo))> {
    match source.parts() {
        Some(ps) => ps.iter().map(|p| (p.first, p.source.line_count(), source_key(p.source.as_ref()))).collect(),
        None => vec![(0, source.line_count(), source_key(source))],
    }
}

/// `value(EXPR)`'s expression, its error as a spec error.
fn parse_value(value: &str) -> Result<ValueExpr, SignalError> {
    ValueExpr::parse(value)
        .map_err(|e| SignalError::Spec(format!("value({}): {} (at {})", value.trim(), e.msg, e.pos + 1)))
}

/// Whether `b` was built for the lifecycles `life` (the same ones).
fn same_life(b: &BuiltParts, life: Option<&Arc<Lifecycles>>) -> bool {
    match (&b.life, life) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Where `sep` is in `s` outside parentheses and quotes, first.
fn find_top(s: &str, sep: char) -> Option<usize> {
    let (mut depth, mut quote) = (0i32, None);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, _) if c == sep && depth <= 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// `s` split at `sep` outside parentheses and quotes.
pub(crate) fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = find_top(rest, sep) {
        out.push(&rest[..i]);
        rest = &rest[i + sep.len_utf8()..];
    }
    out.push(rest);
    out
}

impl From<ValueRef<'_>> for Val {
    fn from(v: ValueRef<'_>) -> Val {
        match v {
            ValueRef::Num(n) => Val::Num(n),
            ValueRef::Enum(t) => Val::Text(t.to_vec()),
        }
    }
}

/// What an advanced value reads on one line ([`Inputs`]).
struct OnLine<'a> {
    own_name: &'a str,
    groups: Vec<(String, Option<Vec<u8>>)>,
    signals: Vec<(String, SignalView, Option<Val>)>,
    /// Its own state before the line.
    own: Option<Val>,
    /// The branch (query) whose value the line takes, and its capture of
    /// the signal's group when that branch has no value.
    branch: usize,
    captured: Option<Vec<u8>>,
}

impl Inputs for OnLine<'_> {
    fn group(&self, name: &str) -> Option<Vec<u8>> {
        self.groups.iter().find(|(g, _)| g == name)?.1.clone()
    }

    fn signal(&self, name: &str, view: SignalView) -> Option<Val> {
        if name == self.own_name {
            return if view == SignalView::State { self.own.clone() } else { None };
        }
        self.signals.iter().find(|(n, v, _)| n == name && *v == view)?.2.clone()
    }
}

/// The signals with a value that read each other in a circle, each with
/// why (`its value reads signals in a circle: a → b → a`).
fn value_cycles(defs: &[Arc<SignalDef>]) -> std::collections::HashMap<String, String> {
    let reads: std::collections::HashMap<&str, Vec<String>> = defs
        .iter()
        .filter_map(|d| {
            let v = d.value.as_ref()?;
            Some((d.name.as_str(), v.signals().into_iter().filter(|s| *s != d.name).collect()))
        })
        .collect();
    // For each, a breadth-first search back to it: polynomial, where a
    // search of every path doubled with each signal (review 2026-12-19).
    let back_to = |name: &str| -> Option<Vec<String>> {
        let mut parent: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        let mut queue = std::collections::VecDeque::from([name]);
        while let Some(at) = queue.pop_front() {
            for next in reads.get(at).into_iter().flatten() {
                if next == name {
                    // The circle: name → … → at → name.
                    let mut trail = vec![name.to_owned()];
                    let mut back = vec![at];
                    while let Some(&p) = parent.get(back[back.len() - 1]) {
                        back.push(p);
                    }
                    trail.extend(back.iter().rev().filter(|&&n| n != name).map(|n| n.to_string()));
                    trail.push(name.to_owned());
                    return Some(trail);
                }
                if next != name && !parent.contains_key(next.as_str()) && reads.contains_key(next.as_str()) {
                    parent.insert(next.as_str(), at);
                    queue.push_back(next.as_str());
                }
            }
        }
        None
    };
    let mut out = std::collections::HashMap::new();
    for &name in reads.keys() {
        if let Some(trail) = back_to(name) {
            out.insert(name.to_owned(), format!("its value reads signals in a circle: {}", trail.join(" → ")));
        }
    }
    out
}

/// Decimal, float or `0x` hex, surrounding blanks ignored; finite only.
fn parse_num(text: &[u8]) -> Option<f64> {
    let s = std::str::from_utf8(text).ok()?.trim();
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok()? as f64,
        None => s.parse::<f64>().ok()?,
    };
    n.is_finite().then_some(n)
}

fn uses_signals(e: &Expr) -> bool {
    match e {
        Expr::And(xs) | Expr::Or(xs) => xs.iter().any(uses_signals),
        Expr::Not(x) => uses_signals(x),
        Expr::Cond(c) => matches!(c, Cond::Signal(_)),
    }
}

/// Every regex not under a NOT, raw or field, in evaluation order.
fn positive_regexes(e: &Expr, neg: bool, f: &mut dyn FnMut(&Regex)) {
    match e {
        Expr::And(xs) | Expr::Or(xs) => xs.iter().for_each(|x| positive_regexes(x, neg, f)),
        Expr::Not(x) => positive_regexes(x, !neg, f),
        Expr::Cond(Cond::RawMatch(re)) if !neg => f(re),
        Expr::Cond(Cond::Field(fc)) if !neg => {
            if let FieldTest::Match(re) = &fc.test {
                f(re)
            }
        }
        Expr::Cond(_) => {}
    }
}

/// The first named group of `q`'s positive regexes, if any.
pub(crate) fn first_group(q: &Query) -> Option<String> {
    let mut out = None;
    positive_regexes(q.expr(), false, &mut |re| {
        if out.is_none() {
            out = re.capture_names().flatten().next().map(str::to_owned);
        }
    });
    out
}

/// The text `group` captured in the first positive regex that has the
/// group and matches its text (the line, or its field). In an OR, only a
/// branch that holds gives it (2026-11-22: `(profile == a AND /x(?<v>…)/)
/// OR (profile == b AND /y(?<v>…)/)` took a's capture on b's lines).
fn capture(e: &Expr, group: &str, ev: &mut Event<'_>) -> Option<Vec<u8>> {
    match e {
        Expr::And(xs) => xs.iter().find_map(|x| capture(x, group, ev)),
        // A single condition holds where its regex captures: no second test.
        Expr::Or(xs) => {
            xs.iter().find_map(|x| if matches!(x, Expr::Cond(_)) || x.eval(ev) { capture(x, group, ev) } else { None })
        }
        Expr::Not(_) => None,
        Expr::Cond(Cond::RawMatch(re)) if has_group(re, group) => {
            re.captures(ev.raw()).and_then(|c| c.name(group)).map(|m| m.as_bytes().to_vec())
        }
        Expr::Cond(Cond::Field(fc)) => match (&fc.test, fc.id.and_then(|id| ev.field(id))) {
            (FieldTest::Match(re), Some(FieldValue::Str(v))) if has_group(re, group) => {
                re.captures(&v).and_then(|c| c.name(group)).map(|m| m.as_bytes().to_vec())
            }
            // A numeric field (DLT `tmsp`, a JSON number) is matched as its
            // decimal text.
            (FieldTest::Match(re), Some(FieldValue::U64(n))) if has_group(re, group) => {
                re.captures(n.to_string().as_bytes()).and_then(|c| c.name(group)).map(|m| m.as_bytes().to_vec())
            }
            (FieldTest::Match(re), Some(FieldValue::F64(x))) if has_group(re, group) => {
                re.captures(x.to_string().as_bytes()).and_then(|c| c.name(group)).map(|m| m.as_bytes().to_vec())
            }
            _ => None,
        },
        Expr::Cond(_) => None,
    }
}

fn has_group(re: &Regex, group: &str) -> bool {
    re.capture_names().flatten().any(|g| g == group)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::SpecList;

    fn value(spec: &str, line: &str) -> Option<SignalValue> {
        SignalDef::parse_spec(spec).unwrap().value(&mut Event::new(line.as_bytes()))
    }

    #[test]
    fn values_from_captures() {
        assert_eq!(value(r"speed=/speed=(?<speed>[\d.]+)/", "x speed=12.5 y"), Some(SignalValue::Num(12.5)));
        assert_eq!(value(r"id=/id=(?<id>\S+)/", "id=0x1f"), Some(SignalValue::Num(31.0)));
        assert_eq!(value(r"speed=/speed=(?<speed>\S+)/", "speed=fast"), None, "not a number");
        assert_eq!(value(r"speed=/speed=(?<speed>\S+)/", "nothing"), None);
        assert_eq!(value(r"gear(g):enum=/gear (?<g>\w)/", "gear D"), Some(SignalValue::Enum(b"D".to_vec())));
        // The whole query has to match, not only the capturing regex.
        assert_eq!(value(r"v=/v=(?<v>\d+)/ AND /ok/", "v=1 bad"), None);
        assert_eq!(value(r"v=/v=(?<v>\d+)/ AND /ok/", "v=1 ok"), Some(SignalValue::Num(1.0)));
        // Under OR, the branch that matched gives the value.
        assert_eq!(value(r"v=/a=(?<v>\d+)/ OR /b=(?<v>\d+)/", "b=7"), Some(SignalValue::Num(7.0)));
        // … the branch as a whole: another branch's regex that captures on
        // the line, its other conditions failing, gives nothing.
        let two = r"v=(/^A/ AND /x=(?<v>\d+)/) OR (/^B/ AND /y=(?<v>\d+)/)";
        assert_eq!(value(two, "B x=1 y=2"), Some(SignalValue::Num(2.0)));
        assert_eq!(value(two, "A x=1 y=2"), Some(SignalValue::Num(1.0)));
        assert_eq!(value(two, "C x=1 y=2"), None);
        assert_eq!(value(r"v=/v=(?<v>\d+)?/", "v="), None, "group took no part");
    }

    #[test]
    fn values_from_a_numeric_field_per_group() {
        use crate::input::mem::{MemSource, Row};
        // `mcnt` stands in for DLT's `tmsp`, `apid` for `ecu`: one signal
        // per ECU, so its resets show.
        let row = |apid, mcnt| Row { text: "x", apid: Some(apid), mcnt: Some(mcnt), level: None };
        let src = MemSource::new(vec![row("A", 10), row("B", 900), row("A", 20), row("B", 5), row("A", 3)]);
        let d = SignalDef::parse_spec(r"up_a=apid == A AND mcnt ~ /(?<up_a>\d+)/").unwrap();
        let series = d.series(&src, &Progress::new()).unwrap();
        let events: Vec<(LineNo, String)> = series.iter().map(|(r, v)| (r, d.format(v))).collect();
        assert_eq!(events, [(0, "10".into()), (2, "20".into()), (4, "3".into())]);
        // Part of the digits, through the per-line path.
        let d = SignalDef::parse_spec(r"hi=mcnt ~ /^(?<hi>\d)\d\d$/").unwrap().bind(crate::input::mem::SCHEMA).unwrap();
        assert_eq!(d.value(&mut Event::from_source(&src, 1)), Some(SignalValue::Num(9.0)));
        assert_eq!(d.value(&mut Event::from_source(&src, 0)), None);
    }

    /// A file opened after another was dropped can get its address, and
    /// the same line count: its events must not come from the cache.
    #[test]
    fn the_cache_tells_files_apart_by_more_than_their_address() {
        // Each made where the last one was (and is gone): one stack slot.
        let ids: Vec<usize> =
            (0..3).map(|_| source_key(&crate::TextFile::from_bytes("a", b"x\n".to_vec())).0).collect();
        assert!(ids[0] != ids[1] && ids[1] != ids[2], "{ids:?}");
        let dlt = |_| source_key(&crate::DltFile::from_bytes("d", Vec::new())).0;
        assert_ne!(dlt(0), dlt(1));
    }

    #[test]
    fn spec_round_trips() {
        for spec in [r"speed:num=/speed=(?<speed>\d+)/", r"gear(g):enum=/gear (?<g>\w)/"] {
            assert_eq!(SignalDef::parse_spec(spec).unwrap().spec(), spec);
        }
        let d = SignalDef::parse_spec(r" Speed =/(?<Speed>\d)/").unwrap();
        assert_eq!((d.name(), d.group(), d.kind()), ("speed", "Speed", SignalKind::Num));
    }

    #[test]
    fn query_groups_are_signals_with_inferred_kinds() {
        let log = "2026-10-17 10:00:01 v=12 gear=D\nboot\n2026-10-17 10:00:02 v=13.5 gear=N\nalt w=7\n";
        let file = crate::TextFile::from_bytes("t", log.as_bytes().to_vec());
        let part = |name, nfd| QueryPart { name, nfd, pins: &[] };
        let pinned = [("v".to_owned(), SignalOptions { kind: Some(SignalKind::Enum), ..Default::default() })];
        let parts = [
            part("speed", r"/^(?<t>\S+ \S+) v=(?<v>[\d.]+) gear=(?<gear>\w)/"),
            // The same group in another query: one signal, the two OR'ed.
            part("alt", r"/alt w=(?<v>\d+)/"),
            // Negated: captures nothing.
            part("not", r"NOT /(?<n>x)/"),
            part("broken", "/("),
        ];
        let sig = query_signals(&parts, &file, &|_| None);
        let got: Vec<(&str, &str, Vec<String>)> =
            sig.iter().map(|d| (d.name(), d.kind().as_str(), d.queries().to_vec())).collect();
        assert_eq!(
            got,
            [
                ("t", "time", vec!["speed".to_owned()]),
                ("v", "num", vec!["speed".to_owned(), "alt".to_owned()]),
                ("gear", "enum", vec!["speed".to_owned()]),
            ]
        );
        let v = &sig[1];
        let series = v.series(&file, &Progress::new()).unwrap();
        let events: Vec<(LineNo, String)> = series.iter().map(|(r, x)| (r, v.format(x))).collect();
        assert_eq!(events, [(0, "12".into()), (2, "13.5".into()), (3, "7".into())]);
        // A pin and a choice win over the values.
        let pinned_parts = [QueryPart { name: "speed", nfd: parts[0].nfd, pins: &pinned }];
        let chosen = |g: &str| (g == "t").then(|| SignalOptions { kind: Some(SignalKind::Enum), ..Default::default() });
        let sig = query_signals(&pinned_parts, &file, &chosen);
        assert_eq!(
            sig.iter().map(|d| d.kind()).collect::<Vec<_>>(),
            [SignalKind::Enum, SignalKind::Enum, SignalKind::Enum]
        );
    }

    /// Owner, 2026-11-14: a query signal takes a saved signal's options: the
    /// pack's (`signals:`) are the defaults, the tab's go over them field by
    /// field; a default that doesn't fit the kind is left out, not the signal.
    #[test]
    fn query_signals_take_the_packs_options_and_the_tabs_over_them() {
        let file = crate::TextFile::from_bytes("t", b"s=up\ns=down\n".to_vec());
        let pins = [("s".to_owned(), SignalOptions::parse("enum:per(ecu1):default(idle)").unwrap())];
        let parts = [QueryPart { name: "p.state", nfd: r"/s=(?<s>\w+)/", pins: &pins }];
        let sig = query_signals(&parts, &file, &|_| None);
        let s = &sig[0];
        assert_eq!((s.kind(), s.per(), s.scope()), (SignalKind::Enum, Some("ecu1"), SignalScope::All));
        assert_eq!(s.default_value(), Some(&SignalValue::Enum(b"idle".to_vec())));
        assert_eq!(s.options(), pins[0].1.over(&SignalOptions { scope: Some(SignalScope::All), ..Default::default() }));
        // The tab's scope and lifecycle over the pack's; the pack's default stays.
        let tab = SignalOptions::parse("filtered:per(boot)").unwrap();
        let s = query_signals(&parts, &file, &|_| Some(tab.clone())).remove(0);
        assert_eq!((s.scope(), s.per()), (SignalScope::Filtered, Some("boot")));
        assert_eq!(s.default_value(), Some(&SignalValue::Enum(b"idle".to_vec())));
        // A number signal can't take the default `idle`: the signal stays.
        let num = SignalOptions { kind: Some(SignalKind::Num), ..Default::default() };
        let s = query_signals(&parts, &file, &|_| Some(num.clone())).remove(0);
        assert_eq!((s.kind(), s.default_value(), s.per()), (SignalKind::Num, None, Some("ecu1")));
        // A value in the pack's options: its kind from the value, not the
        // captured text.
        let pins = [("s".to_owned(), SignalOptions::parse("value($s == up)").unwrap())];
        let parts = [QueryPart { name: "p.state", nfd: r"/s=(?<s>\w+)/", pins: &pins }];
        let s = query_signals(&parts, &file, &|_| None).remove(0);
        assert_eq!((s.kind(), s.value_source()), (SignalKind::Num, None), "the query's, not the signal's own");
        assert_eq!(s.query_values(), [("p.state", Some("$s == up"))]);
        let ev: Vec<_> = s.series(&file, &Progress::new()).unwrap().iter().map(|(r, v)| (r, s.format(v))).collect();
        assert_eq!(ev, [(0, "1".to_owned()), (1, "0".to_owned())]);
        assert_eq!(
            SignalOptions::parse("value($s = up)").unwrap_err().to_string(),
            "value($s = up): write == to compare (at 4)"
        );
    }

    #[test]
    fn each_picked_query_gives_its_own_value() {
        let file = crate::TextFile::from_bytes(
            "t",
            b"engine started\nspeed=10\nengine stopped\nengine stopped speed=20\nengine started\n".to_vec(),
        );
        let one = |v: &str| [("active".to_owned(), SignalOptions::parse(v).unwrap())];
        let (on, off) = (one("value(1)"), one("default(0):value(0)"));
        let speed = [("active".to_owned(), SignalOptions::parse("filtered").unwrap())];
        // Two queries set it without capturing it; a third captures it.
        let parts = [
            QueryPart { name: "p.started", nfd: "/engine started/", pins: &on },
            QueryPart { name: "p.stopped", nfd: "/engine stopped/", pins: &off },
            QueryPart { name: "p.speed", nfd: r"/speed=(?<active>\d+)/", pins: &speed },
        ];
        let sig = query_signals(&parts, &file, &|_| None);
        assert_eq!(sig.len(), 1, "one signal, fed by all three");
        let s = &sig[0];
        assert_eq!(s.queries(), ["p.started", "p.stopped", "p.speed"]);
        assert_eq!(s.query_values(), [("p.started", Some("1")), ("p.stopped", Some("0")), ("p.speed", None)]);
        // The other options are the signal's: the first query's that gives one.
        assert_eq!((s.kind(), s.scope()), (SignalKind::Num, SignalScope::Filtered));
        assert_eq!(s.default_value(), Some(&SignalValue::Num(0.0)));
        let ev: Vec<_> = s.series(&file, &Progress::new()).unwrap().iter().map(|(r, v)| (r, s.format(v))).collect();
        // Line 3 both `stopped` and `speed` match: the first picked counts.
        assert_eq!(ev, [(0, "1".into()), (1, "10".into()), (2, "0".into()), (3, "0".into()), (4, "1".into())]);
        assert_eq!(s.overlaps(&file), 1);
        assert!(s.spec().ends_with("(values: p.started: value(1); p.stopped: value(0); p.speed: its capture)"));
        // In the Selection's order: speed first, it wins on line 3.
        let back = [parts[2].clone(), parts[0].clone(), parts[1].clone()];
        let s = query_signals(&back, &file, &|_| None).remove(0);
        let ev: Vec<_> = s.series(&file, &Progress::new()).unwrap().iter().map(|(r, v)| (r, s.format(v))).collect();
        assert_eq!(ev[3], (3, "20".into()));
        // A value naming a group its query doesn't capture: said.
        let bad = [("active".to_owned(), SignalOptions::parse("value($x)").unwrap())];
        let s = query_signals(&[QueryPart { name: "p.bad", nfd: "/x/", pins: &bad }], &file, &|_| None).remove(0);
        assert_eq!(s.value_error(), Some("the value of p.bad: no regex captures 'x'"));
    }

    /// Review 2026-12-19: a signal's query with a window or first(…) finds
    /// its events, as the same query does as a filter (they came out empty:
    /// the query wasn't prepared).
    #[test]
    fn a_signal_whose_query_has_a_window_or_first_finds_its_events() {
        let file = crate::engine::search::tests::Timed(vec![
            (Some(0.0), "v=1 a"),
            (Some(1.0), "v=2 b"),
            (Some(2.0), "v=3 a"),
            (Some(3.0), "v=4 b"),
        ]);
        let sig = signals(&[
            r"w=before(1s, /a/) AND /v=(?<w>\d+)/",
            r"f=first(/a/) AND /v=(?<f>\d+)/",
            r"g:value($v * 10)=first(/a/) AND /v=(?<v>\d+)/",
        ]);
        // The same queries as filters (fast path against naive).
        let rows = |q: &str| {
            let q = Query::compile_in(q, file.schema(), &sig).unwrap_or_else(|e| panic!("{q}: {e}"));
            crate::engine::search::tests::run_on(&file, &Filter::Query(q))
        };
        assert_eq!(rows(r"before(1s, /a/) AND /v=\d+/"), [0, 1, 2]);
        assert_eq!(rows(r"first(/a/) AND /v=\d+/"), [0]);
        assert_eq!(events_of(&sig, "w", &file), [(0, "1".into()), (1, "2".into()), (2, "3".into())]);
        assert_eq!(events_of(&sig, "f", &file), [(0, "1".into())]);
        assert_eq!(events_of(&sig, "g", &file), [(0, "10".into())]);
        // And used by a filter.
        assert_eq!(rows("@w >= 2"), [1, 2, 3]);
    }

    /// Review 2026-12-19: signals reading each other without a circle are
    /// checked at once (a search of every path doubled with each one).
    #[test]
    fn many_signals_reading_later_ones_are_checked_at_once() {
        let n = 40;
        let specs: Vec<String> = (0..n)
            .map(|i| {
                let reads: Vec<String> = (i + 1..n).map(|j| format!("@s{j}")).collect();
                format!("s{i}:value({})=", if reads.is_empty() { "1".to_owned() } else { reads.join(" + ") })
            })
            .collect();
        let sig = signals(&specs.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(sig.get("s0").unwrap().value_error().is_none());
        // A circle through three, said from each.
        let sig = signals(&["a:value(@b)=", "b:value(@c + @a)=", "c:value(@a)="]);
        let why = |n: &str| sig.get(n).unwrap().value_error().unwrap_or_default().to_owned();
        assert_eq!(why("a"), "its value reads signals in a circle: a → b → a");
        assert_eq!(why("c"), "its value reads signals in a circle: c → a → b → c");
    }

    #[test]
    fn options_read_and_write_back() {
        for spec in ["enum", "num:filtered", "time", "enum:per(ecu1):default(idle)", "filtered", "default(0)"] {
            assert_eq!(SignalOptions::parse(spec).unwrap().spec(), spec);
        }
        assert_eq!(SignalOptions::parse("default(idle):enum").unwrap().spec(), "enum:default(idle)", "kind first");
        assert!(matches!(SignalOptions::parse("big"), Err(SignalError::Spec(m)) if m.contains("unknown kind")));
        assert!(matches!(SignalOptions::parse("per(1x)"), Err(SignalError::Spec(m)) if m.contains("lifecycle")));
        // A saved signal's spec reads the same words.
        let d = SignalDef::parse_spec(r"s:enum:per(ecu1):default(idle)=/s=(?<s>\w+)/").unwrap();
        assert_eq!(d.options().spec(), "enum:per(ecu1):default(idle)");
    }

    #[test]
    fn saved_signals_round_trip_with_their_scope() {
        let mut s = Signals::default();
        s.set(SignalDef::parse_spec(r"lat=/latency=(?<lat>\d+)/").unwrap());
        s.set(SignalDef::parse_spec(r"gear(g):enum:filtered=apid == NAV AND /gear (?<g>\w)/").unwrap());
        s.set(SignalDef::source_time());
        let text = s.to_text();
        assert!(!text.contains("time:time"), "the built-in isn't saved: {text}");
        let (back, errors) = Signals::parse_text(&format!("{text}\n# note\nbad line\n"));
        assert_eq!(errors, ["line 6: 'bad line' isn't NAME[(GROUP)][:KIND][:SCOPE]=QUERY"]);
        assert_eq!(
            back.iter().map(|d| d.spec()).collect::<Vec<_>>(),
            [r"lat:num=/latency=(?<lat>\d+)/", r"gear(g):enum:filtered=apid == NAV AND /gear (?<g>\w)/",]
        );
        assert_eq!(back.get("gear").unwrap().scope(), SignalScope::Filtered);
        assert!(
            matches!(SignalDef::parse_spec("x:sometimes=/(?<x>.)/"), Err(SignalError::Spec(m)) if m.contains("'sometimes'"))
        );
    }

    fn events_of(sig: &Signals, name: &str, file: &dyn LogSource) -> Vec<(LineNo, String)> {
        let d = sig.get(name).unwrap();
        let series = d.series(file, &Progress::new()).unwrap_or_else(|e| panic!("{name}: {e}"));
        series.iter().map(|(r, v)| (r, d.format(v))).collect()
    }

    /// Review 2026-12-19 (performance, architecture): the line window asks
    /// for a series each frame; its state runs should be made once.
    #[test]
    #[ignore = "open: review 2026-12-19 R13"]
    fn runs_are_kept_between_cached_series() {
        let file = crate::TextFile::from_bytes("t", b"gear=P\nx\ngear=D\n".to_vec());
        let d = SignalDef::parse_spec(r"gear:enum=/gear=(?<gear>\w)/").unwrap();
        d.series(&file, &Progress::new()).unwrap();
        let (a, b) = (d.cached_series(&file).unwrap(), d.cached_series(&file).unwrap());
        assert!(std::ptr::eq(a.runs(&file).unwrap(), b.runs(&file).unwrap()), "runs made again for each cached_series");
    }

    fn signals(specs: &[&str]) -> Signals {
        let mut sig = Signals::default();
        for s in specs {
            sig.set(SignalDef::parse_spec(s).unwrap_or_else(|e| panic!("{s}: {e}")));
        }
        sig
    }

    #[test]
    fn advanced_values_read_and_write_back() {
        for spec in [
            "active:num:value($s == started)=/engine (?<s>started|stopped)/",
            "kmh:num:value($v * 3.6)=/speed=(?<v>\\d+)/",
            "starts:num:default(0):value(@starts + 1)=/engine started/",
            "mode:enum:value(idle)=/gear (P|N)/",
            "gap:num:value(@t_rx - @t_tx)=",
            "a:num:value(has($on))=/(?<on>up)/ OR /down/",
        ] {
            let d = SignalDef::parse_spec(spec).unwrap_or_else(|e| panic!("{spec}: {e}"));
            assert_eq!(d.spec(), spec);
            assert_eq!(SignalDef::parse_spec(&d.spec()).unwrap().spec(), spec);
        }
        // The kind: given, else enum for a text, else num.
        assert_eq!(SignalDef::parse_spec("m:value(idle)=/x/").unwrap().kind(), SignalKind::Enum);
        assert_eq!(SignalDef::parse_spec("m:value('a:b')=/x/").unwrap().value_source(), Some("'a:b'"));
        assert_eq!(SignalDef::parse_spec("m:value($v)=/(?<v>.)/").unwrap().kind(), SignalKind::Num);
        assert_eq!(SignalDef::parse_spec("m:enum:value($v)=/(?<v>.)/").unwrap().kind(), SignalKind::Enum);
        let o = SignalOptions::parse("enum:value(@a == 'x:y')").unwrap();
        assert_eq!((o.value.as_deref(), o.spec()), (Some("@a == 'x:y'"), "enum:value(@a == 'x:y')".into()));
        let e = |s: &str| SignalDef::parse_spec(s).unwrap_err().to_string();
        assert_eq!(e("a:value($s = on)=/(?<s>.)/"), "value($s = on): write == to compare (at 4)");
        assert_eq!(e("a:value($x)=/(?<s>.)/"), "group: value: no regex captures 'x' (the query has: s)");
        assert_eq!(e("a:value($x)="), "group: value: $x needs a query with that group (this one has none)");
        assert_eq!(e("a(g):value(1)=/(?<g>.)/"), "a signal with a value takes no (GROUP)");
        assert!(e("a:value(1)=@b > 1").contains("can't use other signals"));
    }

    #[test]
    fn advanced_values_on_lines() {
        let file = crate::TextFile::from_bytes(
            "t",
            b"engine started\nspeed=10\nx\nengine stopped\nspeed=20\nengine started\n".to_vec(),
        );
        let sig = signals(&[
            r"active:value($s == started)=/engine (?<s>started|stopped)/",
            r"kmh:value($v * 3.6)=/speed=(?<v>\d+)/",
            r"starts:default(0):value(@starts + 1)=/engine started/",
            r"at_stop:value(@kmh)=/engine stopped/",
            r"speed=/speed=(?<speed>\d+)/",
            r"twice:value(@speed * 2)=/speed/",
            r"word:value($s)=/engine (?<s>\w+)/",
        ]);
        let ev = |n: &str| events_of(&sig, n, &file);
        let s = |v: &[(LineNo, &str)]| v.iter().map(|(r, x)| (*r, x.to_string())).collect::<Vec<_>>();
        assert_eq!(ev("active"), s(&[(0, "1"), (3, "0"), (5, "1")]));
        assert_eq!(ev("kmh"), s(&[(1, "36"), (4, "72")]));
        assert_eq!(ev("starts"), s(&[(0, "1"), (5, "2")]), "its own state before the line");
        assert_eq!(ev("at_stop"), s(&[(3, "36")]), "another's state on the line");
        assert_eq!(ev("twice"), s(&[(1, "20"), (4, "40")]), "an event on the same line counts");
        assert!(ev("word").is_empty(), "a num signal: text isn't a number");
        // A filter uses them as any signal, the fast path agreeing.
        let f = |q: &str| {
            let q = Query::compile_in(q, file.schema(), &sig).unwrap_or_else(|e| panic!("{q}: {e}"));
            crate::engine::search::tests::run_on(&file, &Filter::Query(q))
        };
        assert_eq!(f("@active == 1"), [0, 1, 2, 5]);
        assert_eq!(f("@starts == 2 OR @kmh > 50"), [4, 5]);
    }

    #[test]
    fn a_counter_starts_again_with_each_lifecycle() {
        let file = crate::TextFile::from_bytes("t", b"boot\nping\nping\nboot\nping\n".to_vec());
        let mut sig = signals(&[r"pings:per(run):default(0):value(@pings + 1)=/ping/"]);
        sig.set(SignalDef::parse_spec("lifecycle run: start /boot/").unwrap());
        assert_eq!(events_of(&sig, "pings", &file), [(1, "1".into()), (2, "2".into()), (4, "1".into())]);
        // Unbound, with each file of a view.
        let sig = signals(&[r"pings:default(0):value(@pings + 1)=/ping/"]);
        let part = |t: &[u8]| -> Box<dyn LogSource> { Box::new(crate::TextFile::from_bytes("t", t.to_vec())) };
        let two = crate::input::concat::Concat::new(vec![part(b"ping\nping\n"), part(b"x\nping\n")]).unwrap();
        assert_eq!(events_of(&sig, "pings", &two), [(0, "1".into()), (1, "2".into()), (3, "1".into())]);
    }

    #[test]
    fn worked_out_from_other_signals_not_queryable() {
        let file = crate::TextFile::from_bytes("t", b"a=1\nb=5\na=3\nx\n".to_vec());
        let sig =
            signals(&[r"a=/a=(?<a>\d)/", r"b=/b=(?<b>\d)/", r"sum:value(@a + @b)=", r"twice:value(@sum * 2)=/x/"]);
        // On every event of an input, once both have a state.
        assert_eq!(events_of(&sig, "sum", &file), [(1, "6".into()), (2, "8".into())]);
        assert_eq!(events_of(&sig, "twice", &file), [(3, "16".into())]);
        assert!(!sig.get("sum").unwrap().is_queryable());
        assert!(!sig.get("twice").unwrap().is_queryable(), "it reads one");
        let e = Query::compile_in("@sum > 1", &[], &sig).unwrap_err();
        assert!(e.msg.contains("a filter can't use it"), "{e}");
        assert!(Query::compile_in("@twice > 1", &[], &sig).is_err());
    }

    #[test]
    fn values_that_cant_be_worked_out_say_why() {
        let file = crate::TextFile::from_bytes("t", b"x\n".to_vec());
        let sig = signals(&[
            r"a:value(@b + 1)=/x/",
            r"b:value(@a + 1)=/x/",
            r"c:value(@nope)=/x/",
            r"n:value(@n + 1)=/x/",
            r"m:default(0):value(@m + 1)=/x/",
            r"f:filtered=/(?<f>x)/",
            r"g:value(@f)=/x/",
        ]);
        let why = |n: &str| sig.get(n).unwrap().value_error().unwrap_or_default().to_owned();
        assert_eq!(why("a"), "its value reads signals in a circle: a → b → a");
        assert_eq!(why("b"), "its value reads signals in a circle: b → a → b");
        assert_eq!(why("c"), "its value reads '@nope', which isn't defined (or is off)");
        assert!(why("n").starts_with("its value reads its own '@n', which has no state"), "{}", why("n"));
        assert_eq!(why("m"), "", "a default starts it");
        assert!(why("g").contains("filtered lines only"));
        assert!(sig.get("a").unwrap().series(&file, &Progress::new()).is_err());
        assert_eq!(sig.get("c").unwrap().failed(&file).as_deref(), Some(why("c").as_str()));
        let e = Query::compile_in("@c > 1", &[], &sig).unwrap_err();
        assert!(e.msg.contains("isn't defined"), "{e}");
        // Defined later: linked then.
        let mut sig = sig;
        sig.set(SignalDef::parse_spec(r"nope=/(?<nope>x)/").unwrap());
        assert_eq!(sig.get("c").unwrap().value_error(), None);
    }

    /// What a line received and what was held before it, a change told as
    /// `@v.changed` does: over files one after another or sorted by time,
    /// lifecycles, defaults and a filter's lines.
    #[test]
    fn received_values_and_what_was_held() {
        let text =
            |t: &str| -> Box<dyn LogSource> { Box::new(crate::TextFile::from_bytes("t", t.as_bytes().to_vec())) };
        // Each event as `row value<before`, `!` where it changed the state.
        let all = |sig: &Signals, src: &dyn LogSource| -> Vec<String> {
            let d = sig.get("v").unwrap();
            let s = d.series(src, &Progress::new()).unwrap();
            let changed = Query::compile_in("@v.changed", src.schema(), sig).unwrap();
            let changed = crate::engine::search::tests::run_on(src, &Filter::Query(changed));
            (0..src.line_count())
                .filter_map(|l| {
                    let r = s.received(l);
                    assert_eq!(r.map(|r| r.value), s.event(l), "line {l}");
                    let r = r?;
                    assert_eq!(r.changed, changed.contains(&l), "line {l}: as @v.changed");
                    let before = r.before.map_or("-".to_owned(), |b| d.format(b));
                    Some(format!("{l} {}<{before}{}", d.format(r.value), if r.changed { "!" } else { "" }))
                })
                .collect()
        };
        let one = signals(&[r"v=/v=(?<v>\d+)/"]);
        let a = "v=1\nx\nv=1\nv=2\n";
        assert_eq!(all(&one, &*text(a)), ["0 1<-!", "2 1<1", "3 2<1!"]);
        // One after another each file starts again, though 2 was held.
        let two = crate::input::concat::Concat::new(vec![text(a), text("v=2\nv=3\n")]).unwrap();
        assert_eq!(all(&one, &two), ["0 1<-!", "2 1<1", "3 2<1!", "4 2<-!", "5 3<2!"]);
        // A lifecycle starts it again where it is bound to one.
        let boots = text("v=1\nboot\nv=1\nv=1\n");
        assert_eq!(all(&one, &*boots), ["0 1<-!", "2 1<1", "3 1<1"]);
        let bound = |spec: &str| {
            let mut sig = signals(&[spec]);
            sig.set(SignalDef::parse_spec("lifecycle run: start /boot/").unwrap());
            sig
        };
        assert_eq!(all(&bound(r"v:per(run)=/v=(?<v>\d+)/"), &*boots), ["0 1<-!", "2 1<-!", "3 1<1"]);
        // From its default, where it has one.
        let per = bound(r"v:per(run):default(1)=/v=(?<v>\d+)/");
        assert_eq!(all(&per, &*text("boot\nv=1\nv=2\nboot\nv=2\n")), ["1 1<1", "2 2<1!", "4 2<1!"]);
        let idle = signals(&[r"v:default(7)=/v=(?<v>\d+)/"]);
        assert_eq!(all(&idle, &*text(a)), ["0 1<7!", "2 1<1", "3 2<1!"]);
        // Built-in signals have no events of their own.
        let time = SignalDef::source_time().series(&*boots, &Progress::new()).unwrap();
        assert_eq!(time.received(0), None);
    }

    /// Files sorted by time are one timeline: what was held may come from
    /// the other file's line.
    #[test]
    fn received_values_in_files_sorted_by_time() {
        let dir = std::env::temp_dir().join(format!("nerka-received-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.log"), dir.join("b.log"));
        std::fs::write(&a, "2025-10-18 10:00:00 v=1\n2025-10-18 10:00:02 v=2\n").unwrap();
        std::fs::write(&b, "2025-10-18 10:00:01 v=2\n2025-10-18 10:00:03 v=1\n").unwrap();
        let options = crate::OpenOptions::default();
        let src = crate::open_merged_by_time(&[a, b], &options, &Progress::new()).unwrap().0;
        let d = SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap();
        let s = d.series(&*src, &Progress::new()).unwrap();
        let got: Vec<_> = (0..4)
            .map(|l| s.received(l).map(|r| (d.format(r.value), r.before.map(|b| d.format(b)), r.changed)).unwrap())
            .collect();
        let row = |v: &str, b: Option<&str>, c| (v.to_owned(), b.map(str::to_owned), c);
        assert_eq!(
            got,
            [row("1", None, true), row("2", Some("1"), true), row("2", Some("2"), false), row("1", Some("2"), true)]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn filtered_events_and_filters() {
        let file = crate::TextFile::from_bytes("t", b"v=1\nv=2\nx\nv=3\nv=4\n".to_vec());
        let d = SignalDef::parse_spec(r"v:filtered=/v=(?<v>\d)/").unwrap();
        let series = d.series(&file, &Progress::new()).unwrap();
        let kept = series.within(&[1, 2, 4]);
        assert_eq!(kept.iter().map(|(r, _)| r).collect::<Vec<_>>(), [1, 4]);
        // The state on a kept line comes from kept events only.
        assert_eq!(kept.state(3).map(|(r, _)| r), Some(1));
        let mut sig = Signals::default();
        sig.set(d);
        let e = Query::compile_in("/x/ OR @v > 1", &[], &sig).unwrap_err();
        assert_eq!(e.pos, 7);
        assert!(e.msg.contains("filtered lines only"), "{e}");
    }

    #[test]
    fn definition_errors() {
        let e = |s: &str| SignalDef::parse_spec(s).unwrap_err();
        assert!(matches!(e("speed"), SignalError::Spec(_)));
        assert!(matches!(e(r"1x=/(?<x>.)/"), SignalError::Name(_)));
        assert!(matches!(e(r"x:float=/(?<x>.)/"), SignalError::Spec(m) if m.contains("'float'")));
        assert!(matches!(e(r"x(y=/(?<y>.)/"), SignalError::Spec(_)));
        assert!(matches!(e(r"x=/(\d)/"), SignalError::Group(m) if m.contains("no named groups")));
        assert!(matches!(e(r"x=/(?<y>\d)/"), SignalError::Group(m) if m.contains("has: y")));
        assert!(matches!(e(r"x=NOT /(?<x>\d)/"), SignalError::Group(_)), "a negated regex captures nothing");
        assert!(matches!(e(r"x=/(?<x>\d)/ AND @y > 1"), SignalError::Query(q) if q.msg.contains("other signals")));
        assert!(matches!(e(r"x=/(?<x>\d)/ AND"), SignalError::Query(_)));
    }

    /// Owner, 2026-11-10: a tab built again from the same definitions is
    /// the same (a Selection change that makes no signal left the checks
    /// out of date). What a lifecycle's library query says counts.
    #[test]
    fn fingerprints_tell_the_same_definitions() {
        let dir = std::env::temp_dir().join(format!("nerka-signal-fp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pack = dir.join("sys.nerka-pack");
        let build = |shutdown: &str| {
            std::fs::write(&pack, format!("pack sys\n\nquery shutdown\n  raw ~ /{shutdown}/\n")).unwrap();
            let mut lib = crate::pack::Library::new();
            lib.load(&pack).unwrap();
            let mut s = Signals::default();
            s.set(SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
            s.set(SignalDef::parse_spec("lifecycle a: reset uptime; planned {sys.shutdown}").unwrap());
            assert!(s.resolve_lifecycles(&lib).is_empty());
            s
        };
        let (one, two) = (build("shutdown"), build("shutdown"));
        assert_eq!(one.fingerprint(), two.fingerprint());
        // Another library text: another lifecycle, though its spec is the same.
        assert_ne!(one.fingerprint(), build("power off").fingerprint());
        // Another definition.
        let mut three = build("shutdown");
        three.set(SignalDef::parse_spec(r"v:enum=/v=(?<v>\d+)/").unwrap());
        assert_ne!(one.fingerprint(), three.fingerprint());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A tab's signals built again (a FIBEX argument or a Selection query
    /// added) keep the events collected for the same definitions; another
    /// definition of the same name collects its own.
    #[test]
    fn signals_built_again_keep_their_events() {
        let file = crate::TextFile::from_bytes("t", b"v=1 w=a\nv=2 w=b\nv=3\n".to_vec());
        let build = |w_kind: &str| {
            let mut s = Signals::default();
            s.set(SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
            s.set(SignalDef::parse_spec(&format!(r"w:{w_kind}=/w=(?<w>\w+)/")).unwrap());
            s
        };
        let old = build("enum");
        for d in old.iter() {
            d.series(&file, &Progress::new()).unwrap();
        }
        let mut new = build("num");
        new.set(SignalDef::parse_spec(r"v2:filtered=/v=(?<v2>\d+)/").unwrap());
        assert!(new.get("v").unwrap().cached_series(&file).is_none(), "a new definition has no events");
        new.adopt_caches(&old);
        let v = new.get("v").unwrap().cached_series(&file).expect("taken over");
        assert_eq!(v.len(), 3);
        assert!(new.get("v").unwrap().shares_events_with(old.get("v").unwrap()));
        assert!(new.get("w").unwrap().cached_series(&file).is_none(), "another kind: collected again");
        assert!(new.get("v2").unwrap().cached_series(&file).is_none(), "another group: collected again");
        // Taking over twice changes nothing.
        let fp = new.fingerprint();
        new.adopt_caches(&old);
        assert_eq!(new.fingerprint(), fp);
    }
}
