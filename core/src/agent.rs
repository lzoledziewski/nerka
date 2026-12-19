//! Structured results for scripts and agents (`docs/dev/ai.md`): a line
//! and a source's summary as [`Value`]s. The CLI's `--json` prints them;
//! the MCP bridge (workflow B) answers with the same, so what an agent got
//! there can be reproduced with `nerka … --json`.
//!
//! Times are RFC 3339 in UTC whatever the local-time switch says
//! ([`time_text`]); lines are numbered from 1, in their own file.

use crate::json::Value;
use crate::{Event, FieldId, FieldKind, FieldValue, Level, LineNo, LogSource, Progress, Result};
use rayon::prelude::*;

/// A time as RFC 3339 in UTC, `2026-11-07T10:00:00.250000Z`, whatever the
/// local-time switch says; a time of day without a date (a log whose
/// lines start with `10:00:01.250`) as `10:00:01.250000`.
pub fn time_text(t: f64) -> String {
    let s = crate::time::format_utc(t, 6);
    let b = s.as_bytes();
    if b.len() >= 19 && b[4] == b'-' && b[7] == b'-' && b[10] == b' ' {
        format!("{}T{}Z", &s[..10], &s[11..])
    } else {
        s
    }
}

/// A field kind as `open --json` names it: `text`, `number`, `name`.
pub fn kind_name(k: FieldKind) -> &'static str {
    match k {
        FieldKind::Str => "text",
        FieldKind::U64 | FieldKind::F64 => "number",
        FieldKind::Name => "name",
    }
}

/// The fields a line object carries besides its own (`--fields a,b`),
/// checked against the source's.
#[derive(Debug, Default)]
pub struct Fields(Vec<(String, FieldId)>);

impl Fields {
    /// `names` (any case) found in `source`'s fields; an unknown one is an
    /// error listing those it has.
    pub fn parse(names: &[String], source: &dyn LogSource) -> std::result::Result<Fields, String> {
        let schema = source.schema();
        let mut out = Vec::new();
        for n in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            match schema.iter().position(|d| d.name.eq_ignore_ascii_case(n)) {
                Some(id) => out.push((schema[id].name.to_string(), id)),
                None if schema.is_empty() => {
                    return Err(format!("no field '{n}': this file has none (plain text: raw and level)"));
                }
                None => {
                    let known: Vec<&str> = schema.iter().map(|d| d.name.as_ref()).collect();
                    return Err(format!("no field '{n}' (fields: {})", known.join(", ")));
                }
            }
        }
        Ok(Fields(out))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A field's value, typed: text as a string, numbers as numbers.
pub fn field_value(v: FieldValue<'_>) -> Value {
    match v {
        FieldValue::Str(b) => Value::Str(String::from_utf8_lossy(&b).into_owned()),
        FieldValue::U64(n) => Value::UInt(n),
        FieldValue::F64(f) => Value::Float(f),
    }
}

/// A row's `raw` as queries see it ([`LogSource::raw_bytes`]): a text
/// line beside a DLT is its own line, not the row the view draws (R6).
pub fn raw_text(source: &dyn LogSource, row: LineNo) -> Option<String> {
    source.raw_bytes(row).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The bookmark on `row` as `marks --json` and the MCP tools give it:
/// `place` (its file and line) with its name, note, author (`ai`, or null
/// for the user's) and whether its anchor didn't find its line when the
/// bookmarks were read (`unsure`); the caller adds `raw` where it shows it.
pub fn bookmark(mut place: Value, marks: &crate::Bookmarks, row: LineNo) -> Value {
    place
        .push("name", marks.name(row))
        .push("note", marks.note(row))
        .push("author", marks.author(row))
        .push("unsure", marks.is_unsure(row));
    place
}

/// Row `row` of `source` as `{"file", "line", "time", "level", "raw"}`
/// and, when asked for, `"fields": {…}`. `file` and `line` are where the
/// row is: its own file and its line there (0-based here, from 1 in the
/// object). `time` and `level` are null on a line without one. A request
/// or answer a protocol pairs has `"pair"`: the other's line, in the same
/// file.
pub fn line(source: &dyn LogSource, row: LineNo, file: &str, line: LineNo, fields: &Fields) -> Value {
    let mut v = Value::new_object();
    v.push("file", file).push("line", line + 1);
    // A record of several lines: how many (its `line` is its first, in the
    // file: owner, 2026-11-25, one numbering).
    if let Some(n) = lines_in_record(source, row) {
        v.push("lines", n);
    }
    v.push("time", source.time(row).map(time_text))
        .push("level", Event::from_source(source, row).level().map(Level::as_str))
        .push("raw", raw_text(source, row));
    if let Some(p) = source.paired(row) {
        v.push("pair", source.line_in_file(p) + 1);
    }
    if !fields.0.is_empty() {
        let f =
            fields.0.iter().map(|(name, id)| (name.clone(), source.field(row, *id).map_or(Value::Null, field_value)));
        v.push("fields", Value::Object(f.collect()));
    }
    v
}

/// Lines by level, in the order of [`Level`], and those without one.
pub fn level_counts(source: &dyn LogSource, progress: &Progress) -> Result<([u64; 7], u64)> {
    const CHUNK: u64 = 1 << 16;
    let n = source.line_count();
    let chunks: Vec<[u64; 8]> = (0..n.div_ceil(CHUNK))
        .into_par_iter()
        .map(|c| {
            let mut counts = [0u64; 8];
            if progress.is_cancelled() {
                return counts;
            }
            for row in c * CHUNK..((c + 1) * CHUNK).min(n) {
                let i = Event::from_source(source, row).level().map_or(7, |l| l as usize);
                counts[i] += 1;
            }
            counts
        })
        .collect();
    if progress.is_cancelled() {
        return Err(crate::Error::Cancelled);
    }
    let mut all = [0u64; 8];
    for c in chunks {
        for (a, b) in all.iter_mut().zip(c) {
            *a += b;
        }
    }
    Ok(([all[0], all[1], all[2], all[3], all[4], all[5], all[6]], all[7]))
}

/// Lines looked at from each end for the first and last time.
const TIME_LOOK: u64 = 10_000;

/// The first and last time among the first and last `TIME_LOOK` lines.
pub fn time_span(source: &dyn LogSource) -> Option<(f64, f64)> {
    let n = source.line_count();
    let first = (0..n.min(TIME_LOOK)).find_map(|l| source.time(l))?;
    let last = (n.saturating_sub(TIME_LOOK)..n).rev().find_map(|l| source.time(l))?;
    Some((first, last))
}

/// What `nerka open --json` says about a view: its files, format, size,
/// lines, index, columns, fields (name, kind, costly), protocols, first
/// and last time, lines per level, how each file was read, and the notes
/// (what was skipped or dropped).
pub fn summary(source: &dyn LogSource, files: &[String], index_seconds: f64, progress: &Progress) -> Result<Value> {
    let info = source.info();
    let mut v = Value::new_object();
    v.push("files", files.to_vec())
        .push("format", source.format())
        .push("size", source.size_bytes())
        .push("lines", source.line_count())
        .push("index_bytes", source.index_memory_bytes())
        .push("index_seconds", index_seconds);
    let columns: Vec<&str> = source.columns().iter().map(|c| c.name.as_ref()).collect();
    v.push("columns", columns);
    let fields = source.schema().iter().map(|d| {
        Value::object([
            ("name", Value::from(d.name.as_ref())),
            ("kind", kind_name(d.kind).into()),
            ("costly", d.costly.into()),
        ])
    });
    v.push("fields", Value::Array(fields.collect()));
    v.push("protocols", info.protocols.clone());
    v.push(
        "time",
        time_span(source).map_or(Value::Null, |(a, b)| {
            Value::object([("first", time_text(a).into()), ("last", time_text(b).into())])
        }),
    );
    let (counts, none) = level_counts(source, progress)?;
    let mut levels = Value::new_object();
    for (l, n) in [Level::Trace, Level::Debug, Level::Info, Level::Notice, Level::Warn, Level::Error, Level::Fatal]
        .into_iter()
        .zip(counts)
    {
        levels.push(l.as_str(), n);
    }
    levels.push("none", none);
    v.push("levels", levels);
    let reading = info.reading.iter().map(|r| {
        Value::object([
            ("file", Value::from(r.file.as_str())),
            ("profile", r.profile.as_str().into()),
            ("why", r.why.as_str().into()),
            ("time", r.time.as_str().into()),
            ("offset", r.offset.into()),
        ])
    });
    v.push("reading", Value::Array(reading.collect()));
    v.push("notes", info.notes.clone());
    v.push("hints", hints(source));
    Ok(v)
}

/// What a run has defined besides the file's fields, for `nerka open`
/// (`defined`): the signals (`@name`), lifecycles and checks, each with its
/// spec, whether it is on, and where it is from: `given` (this command
/// line; `given` holds those names), `agent` (an agent defined it on the
/// file in a window; `agent` holds those) or `saved` (the user's, from
/// nerka-gui). Built-ins (`@time`, `@line`) aren't listed.
pub fn defined(
    signals: &crate::signal::Signals,
    checks: &crate::check::Checks,
    given: &[String],
    agent: &[String],
) -> Value {
    let has = |names: &[String], name: &str| names.iter().any(|g| g.eq_ignore_ascii_case(name));
    let from = |name: &str| {
        if has(given, name) {
            "given"
        } else if has(agent, name) {
            "agent"
        } else {
            "saved"
        }
    };
    let item = |name: &str, spec: String, on: bool| {
        Value::object([
            ("name", Value::from(name)),
            ("spec", spec.into()),
            ("on", on.into()),
            ("from", from(name).into()),
        ])
    };
    let mine = || signals.iter().filter(|d| !d.is_from_source() && !d.is_check());
    let (lifes, sigs): (Vec<_>, Vec<_>) = mine().partition(|d| d.as_lifecycle().is_some());
    Value::object([
        ("signals", Value::Array(sigs.iter().map(|d| item(d.name(), d.spec(), d.is_on())).collect())),
        ("lifecycles", Value::Array(lifes.iter().map(|d| item(d.name(), d.spec(), d.is_on())).collect())),
        ("checks", Value::Array(checks.iter().map(|c| item(c.name(), c.spec(), c.is_on())).collect())),
    ])
}

/// Where each row of a view is: its file (an index into the view's
/// files) and its line there (0-based), merged by time or not. A record's
/// line is the line it starts at in its file (owner, 2026-11-25: one
/// numbering, the file's, in the gutter, the CLI, JSON and MCP).
pub fn locator(source: &dyn LogSource) -> impl Fn(LineNo) -> (usize, LineNo) + '_ {
    let (inner, line_of) = match source.reordered() {
        Some(r) => (r.inner, Some(r.line_of)),
        None => (source, None),
    };
    let starts: Vec<LineNo> = inner.part_files().iter().map(|&(first, _)| first).collect();
    move |row| {
        let l = line_of.map_or(row, |m| m[row as usize]);
        let k = starts.partition_point(|&s| s <= l).saturating_sub(1);
        let line = inner.file_line(l).unwrap_or_else(|| l - starts.get(k).copied().unwrap_or(0));
        (k, line)
    }
}

/// How many lines record `row` holds, if it is a record of several.
pub fn lines_in_record(source: &dyn LogSource, row: LineNo) -> Option<u64> {
    record_first_line(source, row)?;
    let n = source.raw_bytes(row)?.iter().filter(|&&b| b == b'\n').count() as u64 + 1;
    (n > 1).then_some(n)
}

/// The row of `source` holding line `line` (0-based) of its file `k`, as
/// [`locator`] numbers them: a record holds its lines. `Err` says the
/// file's lines.
pub fn row_of_file_line(source: &dyn LogSource, k: usize, line: LineNo) -> std::result::Result<LineNo, String> {
    let (inner, row_of) = match source.reordered() {
        Some(r) => (r.inner, Some(r.row_of)),
        None => (source, None),
    };
    let (start, count) = inner.part_files().get(k).copied().unwrap_or((0, inner.line_count()));
    let first_of = |i: LineNo| inner.file_line(start + i).unwrap_or(i);
    let lines = match count.checked_sub(1) {
        Some(last) => {
            let more = inner.raw_bytes(start + last).map_or(0, |b| b.iter().filter(|&&c| c == b'\n').count());
            first_of(last) + more as u64 + 1
        }
        None => 0,
    };
    if line >= lines {
        return Err(format!("the file has lines 1 to {lines}"));
    }
    // The last row starting at or before the line.
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if first_of(mid) <= line { lo = mid + 1 } else { hi = mid }
    }
    let l = start + lo.saturating_sub(1);
    Ok(row_of.map_or(l, |m| m[l as usize]))
}

/// Where query `h` matches inside record `row` (its lines after the first):
/// the first such line in the file (0-based) and how many lines match.
pub fn record_matches(source: &dyn LogSource, row: LineNo, h: &crate::Highlighter) -> Option<(LineNo, usize)> {
    let first = record_first_line(source, row)?.checked_sub(1)?;
    let bytes = source.raw_bytes(row)?;
    if !bytes.contains(&b'\n') {
        return None;
    }
    let mut lines: Vec<usize> =
        h.spans(&bytes).iter().map(|r| bytes[..r.start].iter().filter(|&&b| b == b'\n').count()).collect();
    lines.dedup();
    let n = lines.len();
    let at = *lines.first()?;
    Some((first + at as u64, n))
}

/// A view: its source and its files' names, as JSON places and lines
/// name them.
pub struct View<'a> {
    pub source: &'a dyn LogSource,
    pub files: &'a [String],
    /// A view of one file names it once (a page's `file`), not on each
    /// line (the path was most of an answer).
    pub compact: bool,
    /// A line's `raw` at most this many characters, cut with `…` and its
    /// length said (`"raw_chars"`); 0: whole (a DLT
    /// payload of hex ran to thousands of characters a line).
    pub width: usize,
    /// The query the lines answer: a record says which of its lines match
    /// (`"match_line"`, `"matches"`; owner, 2026-11-25).
    pub matches: Option<&'a crate::Highlighter>,
}

/// MCP's default [`View::width`].
pub const WIDTH: usize = 500;

/// `v`'s `raw` cut to `width` characters (0: whole), its length then said.
pub fn cut_raw(v: &mut Value, width: usize) {
    let Value::Object(pairs) = v else { return };
    let Some(at) = pairs.iter().position(|(k, _)| k == "raw") else { return };
    let Value::Str(raw) = &mut pairs[at].1 else { return };
    let chars = raw.chars().count();
    if width == 0 || chars <= width {
        return;
    }
    let end = raw.char_indices().nth(width).map_or(raw.len(), |(i, _)| i);
    raw.truncate(end);
    raw.push('…');
    pairs.insert(at + 1, ("raw_chars".into(), Value::from(chars)));
}

/// Where record `row` of a source read as records starts in its file
/// (line from 1), through views of several files; `None` when a row is a line.
pub fn record_first_line(source: &dyn LogSource, row: LineNo) -> Option<u64> {
    // Sorted by time: the row's line in the files, then where it starts.
    if let Some(r) = source.reordered() {
        return record_first_line(r.inner, *r.line_of.get(row as usize)?);
    }
    source.file_line(row).map(|l| l + 1)
}

impl View<'_> {
    /// Row `row`'s file name and line in it (0-based); compact, a view of
    /// several files names each by its file name (the paths are given
    /// once, in a page's `files`).
    pub fn at(&self, row: LineNo) -> (&str, LineNo) {
        let (k, line) = locator(self.source)(row);
        let file = self.files.get(k).or(self.files.first()).map_or("", String::as_str);
        if self.compact && self.files.len() > 1 {
            let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
            return (name, line);
        }
        (file, line)
    }

    /// One file named once: lines and places leave `file` out.
    fn one_file(&self) -> bool {
        self.compact && self.files.len() == 1
    }

    /// `{"file", "line"}` (from 1, in the file: a record's first line) of
    /// row `row`.
    pub fn place(&self, row: LineNo) -> Value {
        let (file, line) = self.at(row);
        let mut v = Value::new_object();
        if !self.one_file() {
            v.push("file", file);
        }
        v.push("line", line + 1);
        v
    }

    /// Row `row` as a line object ([`line()`]).
    pub fn line(&self, row: LineNo, fields: &Fields) -> Value {
        let (file, line_no) = self.at(row);
        let mut v = line(self.source, row, file, line_no, fields);
        if let Value::Object(pairs) = &mut v {
            if self.one_file() {
                pairs.retain(|(k, _)| k != "file");
            }
            // Compact: a line without a time or a level doesn't say so on
            // each line (the evaluation).
            if self.compact {
                pairs.retain(|(k, v)| !(matches!(k.as_str(), "time" | "level") && v.is_null()));
            }
        }
        if let Some((at, n)) = self.matches.and_then(|h| record_matches(self.source, row, h)) {
            v.push("match_line", at + 1).push("matches", n);
        }
        cut_raw(&mut v, self.width);
        v
    }

    /// A page of `rows`: `{"total", "lines": [...], "more", "skip"}`,
    /// `skip` rows left out first, at most `max` given (`more`: how many
    /// after them; `skip`: where the next page starts). `matched` marks a
    /// line with `"match"` (lines around matches).
    pub fn page(
        &self,
        rows: &[LineNo],
        skip: u64,
        max: u64,
        fields: &Fields,
        matched: Option<&dyn Fn(LineNo) -> bool>,
    ) -> Value {
        let from = (skip as usize).min(rows.len());
        let to = from.saturating_add(max as usize).min(rows.len());
        let lines = rows[from..to].iter().map(|&r| {
            let mut v = self.line(r, fields);
            if let Some(m) = matched {
                v.push("match", m(r));
            }
            v
        });
        let mut v = Value::object([("total", Value::from(rows.len()))]);
        if self.one_file() {
            v.push("file", self.files[0].as_str());
        } else if self.compact {
            v.push("files", self.files.to_vec());
        }
        v.push("lines", Value::Array(lines.collect())).push("more", rows.len() - to).push("skip", to);
        v
    }
}

/// What a source's lines suggest about reading it (the evaluation):
/// a stack dump read better as records, a log without times. Looks at
/// the first 200,000 lines.
pub fn hints(source: &dyn LogSource) -> Vec<String> {
    let n = source.line_count().min(200_000);
    let (mut go, mut go_first, mut java) = (0u64, 0u64, 0u64);
    // Go crashes (`panic: `, `fatal error: `, `SIGABRT: abort`): the first.
    let (mut crashes, mut crash_first) = (0u64, 0u64);
    for l in 0..n {
        let Some(t) = source.line_text(l) else { continue };
        let crash = t.starts_with("panic: ")
            || t.starts_with("fatal error: ")
            || t.strip_prefix("SIG")
                .is_some_and(|r| r.split_once(": ").is_some_and(|(s, _)| s.bytes().all(|b| b.is_ascii_uppercase())));
        if crash {
            if crashes == 0 {
                crash_first = l + 1;
            }
            crashes += 1;
        }
        if let Some(rest) = t.strip_prefix("goroutine ")
            && rest.starts_with(|c: char| c.is_ascii_digit())
        {
            if go == 0 {
                go_first = l + 1;
            }
            go += 1;
        } else if t.starts_with(char::is_whitespace) && t.trim_start().starts_with("at ") && t.ends_with(')') {
            java += 1;
        }
    }
    let mut out = Vec::new();
    // An uptime at the start of each line (`[ 2088.354600]`: dmesg, a
    // daemon's own output): a profile reads it as the line's time.
    let uptimes = (0..n.min(200))
        .filter_map(|l| source.line_text(l))
        .filter(|t| {
            let b = t.as_bytes();
            b.first() == Some(&b'[') && {
                let rest = t[1..].trim_start();
                let num = rest.split(']').next().unwrap_or("");
                !num.is_empty() && num.contains('.') && num.bytes().all(|c| c.is_ascii_digit() || c == b'.')
            }
        })
        .count() as u64;
    if uptimes >= 3 && uptimes * 2 >= n.min(200) && time_span(source).is_none() {
        let profile = "uptime: time /^.[ ]*(?<time>[0-9]+[.][0-9]+)/; numbers s";
        out.push(format!(
            "lines start with an uptime in seconds ([ 2088.354600]): read it as their time with a profile, \
             --profile '{profile}' --profile uptime (window: Settings → Profiles…); then before / after and \
             gaps work"
        ));
    }
    if go >= 3 && crashes >= 2 && !source.format().starts_with("text records") {
        // A server's log with crashes in it (a model server's
        // runner, five times): the dumps are what followed, not the story.
        out.push(format!(
            "{crashes} Go crashes with goroutine dumps (the first at line {crash_first}, {go} goroutines in all): \
             what led to each is usually in the lines just before it (filter 'level >= WARN', or lines around \
             it); to read a dump's stacks, read as records start=/^goroutine [0-9]/ end=/^$/ (CLI: --records \
             'start=/^goroutine [0-9]/ end=/^$/'; window: set_records)"
        ));
    } else if go >= 3 && !source.format().starts_with("text records") {
        out.push(format!(
            "a Go goroutine dump ({go} goroutines from line {go_first}): read as records start=/^goroutine [0-9]/ end=/^$/ \
             (CLI: --records 'start=/^goroutine [0-9]/ end=/^$/'; window: set_records), each goroutine is one record and \
             patterns groups identical stacks (lines before the dump stay rows: patterns --in 'raw ~ /^goroutine/' \
             keeps the goroutines only)"
        ));
    }
    if java >= 5 && !source.format().starts_with("text records") {
        out.push(
            "Java stack traces: read as records start=/^\\S/ (CLI: --records 'start=/^\\S/'; window: set_records), \
             each line keeps its indented `at` lines"
                .into(),
        );
    }
    let uptime_said = out.iter().any(|h| h.starts_with("lines start with an uptime"));
    if source.line_count() > 0 && time_span(source).is_none() && !uptime_said {
        // Many lines start with a time, but under half: entries that span
        // lines (a payload, a trace), read best as records starting at the
        // time (a server's trace log).
        let tried: Vec<String> = (0..source.line_count().min(200))
            .filter_map(|l| source.line_text(l).map(|t| t.into_owned()))
            .filter(|t| !t.trim().is_empty())
            .collect();
        let timed = tried.iter().filter(|t| crate::time::leading_time(t, crate::time::Zone::Utc).is_some()).count();
        // The first line timed is enough: an entry may be long (a Python
        // traceback of ~17 lines: 6 % of the lines start with a time).
        let first_timed = tried.first().is_some_and(|t| crate::time::leading_time(t, crate::time::Zone::Utc).is_some());
        if timed >= 3 && (first_timed || timed * 10 >= tried.len()) && !source.format().starts_with("text records") {
            let split = "start=/^[0-9]{4}[-/][0-9]{2}[-/][0-9]{2}.[0-9]/";
            out.push(format!(
                "{timed} of the first {} lines start with a time: its entries span several lines; read as records \
                 {split} (CLI: --records '{split}'; window: set_records), each entry is one record with its time",
                tried.len()
            ));
        } else if let Some(hint) = later_time_hint(&tried) {
            out.push(hint);
        } else {
            out.push(
                "no line has a time: before / after (context by time) can't work; read around a line with lines".into(),
            );
        }
    }
    out
}

/// Lines whose time comes after a few words (a file name, a label: LogHub's
/// OpenStack `nova-api.log.1 2017-05-16 15:16:01.511 …`): the profile that
/// reads it, when most of `tried` have one after the same number of words.
fn later_time_hint(tried: &[String]) -> Option<String> {
    use crate::time::{Zone, leading_time};
    fn after(t: &str, k: usize) -> Option<Vec<&str>> {
        let words: Vec<&str> = t.split_whitespace().skip(k).collect();
        (!words.is_empty()).then_some(words)
    }
    for k in 1..=4 {
        let timed =
            tried.iter().filter(|t| after(t, k).is_some_and(|w| leading_time(&w.join(" "), Zone::Utc).is_some()));
        if timed.clone().count() * 2 <= tried.len() {
            continue;
        }
        let words = after(timed.clone().next()?, k)?;
        // One word holds the whole time (`2017-05-16T15:16:01`), else two (a
        // date and a time of day).
        let one = leading_time(words[0], Zone::Utc);
        let group = if one.is_some() && one == leading_time(&words.join(" "), Zone::Utc) { r"\S+" } else { r"\S+ \S+" };
        let re = format!(r"^(?:\S+\s+){{{k}}}(?<time>{group})");
        return Some(format!(
            "lines start with a time after {k} word(s): read it with a profile, CLI --profile 'timed: time /{re}/' \
             (window: the user sets it, Files… or ⚙ Settings → Profiles…); then before / after work"
        ));
    }
    None
}

/// What [`patterns`] adds to each pattern.
#[derive(Debug, Clone, Copy, Default)]
pub struct PatternDetail {
    /// Each slot's values: count, first and last line.
    pub values: bool,
    /// An NFD query finding its lines.
    pub queries: bool,
    /// Its first N lines (0: all).
    pub lines: Option<usize>,
}

/// Patterns as `{"total", "patterns": [...], "more"}`, the first `top`
/// (0: all) in their order.
pub fn patterns(ps: &crate::pattern::Patterns, view: &View, top: usize, detail: PatternDetail) -> Value {
    let shown = if top == 0 { ps.patterns.len() } else { top.min(ps.patterns.len()) };
    let none = Fields::default();
    let mut list = Vec::new();
    for p in &ps.patterns[..shown] {
        let mut v = Value::new_object();
        v.push("count", p.count())
            .push("share", p.count() as f64 / ps.total().max(1) as f64)
            .push("first", view.place(p.first()))
            .push("last", view.place(p.last()))
            .push("fields", Value::object(p.fields.iter().map(|(n, x)| (n.to_string(), Value::from(x.to_string())))))
            .push("template", p.template())
            .push("unsorted", p.unsorted);
        if detail.values {
            let slots = p.slots().enumerate().map(|(k, s)| {
                let vals = s.values.iter().map(|x| {
                    Value::object([
                        ("value", Value::from(x.value().to_string())),
                        ("count", x.count().into()),
                        ("first", view.place(x.first())),
                        ("last", view.place(x.last())),
                    ])
                });
                Value::object([
                    ("slot", Value::from(k + 1)),
                    ("kind", (if s.is_state() { "state" } else { "values" }).into()),
                    ("overflow", s.overflow.into()),
                    ("values", Value::Array(vals.collect())),
                ])
            });
            v.push("slots", Value::Array(slots.collect()));
        }
        if detail.queries {
            v.push("query", ps.query(p));
        }
        if let Some(n) = detail.lines {
            let n = if n == 0 { usize::MAX } else { n };
            v.push("lines", Value::Array(p.lines[0].iter().take(n).map(|&l| view.line(l, &none)).collect()));
            v.push("lines_more", p.lines[0].len().saturating_sub(n));
        }
        list.push(v);
    }
    let mut v = Value::object([("total", Value::from(ps.total()))]);
    v.push("patterns", Value::Array(list)).push("more", ps.patterns.len() - shown);
    v
}

/// The differences of a comparison as `{"a", "b", "min_score",
/// "differences": [...], "more"}`: `sides` describe A and B (file, filter,
/// lines), `views` place their lines.
pub fn compare(
    ps: &crate::pattern::Patterns,
    diffs: &[crate::pattern::Difference],
    views: [&View; 2],
    sides: [Value; 2],
    listed: &crate::pattern::Listed,
    top: usize,
    queries: bool,
) -> Value {
    use crate::pattern::Change;
    let shown = if top == 0 { diffs.len() } else { top.min(diffs.len()) };
    let mut list = Vec::new();
    for d in &diffs[..shown] {
        let p = &ps.patterns[d.pattern];
        let side = compare_side(d);
        let mut v = Value::new_object();
        v.push("change", d.change.name()).push("score", d.score).push("a", d.counts[0]).push("b", d.counts[1]);
        if matches!(d.change, Change::Changed | Change::Same) {
            v.push("ratio", d.ratio());
        }
        let at = match d.value {
            None => p.sides[side].first,
            Some((s, k)) => p.slots().nth(s).expect("a slot").values[k].sides[side].first,
        };
        v.push("first", views[side].place(at)).push("side", ["a", "b"][side]);
        v.push("fields", Value::object(p.fields.iter().map(|(n, x)| (n.to_string(), Value::from(x.to_string())))));
        v.push("template", p.template());
        if let Some((s, k)) = d.value {
            v.push("slot", s + 1).push("value", p.slots().nth(s).expect("a slot").values[k].value().to_string());
        }
        if queries {
            v.push("query", ps.query(p));
        }
        list.push(v);
    }
    let [a, b] = sides;
    let mut v = Value::object([("a", a), ("b", b)]);
    v.push("min_score", listed.min_score)
        .push("show", listed.changes_text())
        .push("rows", listed.rows.name())
        .push("differences", Value::Array(list))
        .push("more", diffs.len() - shown);
    v
}

/// Where to look for a difference: the side it's on, or grew on.
pub fn compare_side(d: &crate::pattern::Difference) -> usize {
    use crate::pattern::Change;
    match d.change {
        Change::New => 1,
        Change::Gone => 0,
        Change::Changed | Change::Same => usize::from(d.ratio() >= 1.0),
    }
}

/// A signal's values between rows `from` and `to` (inclusive): how many
/// events; a number's first, last, minimum and maximum; an enum's states
/// with their counts; and at most `points` events spread over the range
/// (an enum: its changes first), each with its place and time.
pub fn signal(
    def: &crate::SignalDef,
    series: &crate::signal::SignalSeries,
    view: &View,
    from: LineNo,
    to: LineNo,
    points: usize,
) -> Value {
    use crate::signal::ValueRef;
    let events: Vec<(LineNo, ValueRef)> = series.iter().filter(|(r, _)| (from..=to).contains(r)).collect();
    let mut v = Value::object([("name", Value::from(def.name())), ("kind", def.kind().as_str().into())]);
    v.push("events", events.len());
    let at = |(row, val): (LineNo, ValueRef)| {
        let mut p = view.place(row);
        p.push("time", view.source.time(row).map(time_text));
        p.push(
            "value",
            match val {
                ValueRef::Num(n) => Value::from(n),
                ValueRef::Enum(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
            },
        );
        p
    };
    if let (Some(&first), Some(&last)) = (events.first(), events.last()) {
        v.push("first", at(first)).push("last", at(last));
    }
    let nums: Vec<f64> =
        events.iter().filter_map(|(_, x)| if let ValueRef::Num(n) = x { Some(*n) } else { None }).collect();
    if !nums.is_empty() {
        v.push("min", nums.iter().copied().fold(f64::INFINITY, f64::min));
        v.push("max", nums.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    }
    // An enum: its states and how often each came; its changes.
    let mut shown: Vec<(LineNo, ValueRef)> = Vec::new();
    if nums.is_empty() && !events.is_empty() {
        let mut states: Vec<(String, u64)> = Vec::new();
        let mut last: Option<&[u8]> = None;
        for &(row, x) in &events {
            if let ValueRef::Enum(t) = x {
                let name = String::from_utf8_lossy(t).into_owned();
                match states.iter_mut().find(|(n, _)| *n == name) {
                    Some(s) => s.1 += 1,
                    None => states.push((name, 1)),
                }
                if last != Some(t) {
                    shown.push((row, x));
                    last = Some(t);
                }
            }
        }
        v.push("states", Value::object(states.into_iter().map(|(n, c)| (n, Value::from(c)))));
        v.push("changes", shown.len());
    } else {
        shown = events.clone();
    }
    // At most `points`, spread evenly, the first and the last kept.
    let n = shown.len();
    let picked: Vec<(LineNo, ValueRef)> = if n <= points.max(2) {
        shown
    } else {
        let k = points.max(2);
        (0..k).map(|i| shown[i * (n - 1) / (k - 1)]).collect()
    };
    v.push("thinned", picked.len() < n);
    v.push("points", Value::Array(picked.into_iter().map(at).collect()));
    v
}

/// A lifecycle definition's runs, as `nerka lifecycles --json` gives them
/// (`lifecycles`, `issues`, `summary`), for one definition: its runs from
/// the `skip`th, `max` at most, and `more` (the `skip` for the next page)
/// if some are left; its issues and summary always whole.
pub fn lifecycles(name: &str, l: &crate::lifecycle::Lifecycles, view: &View, skip: usize, max: usize) -> Value {
    let lives = l.lives.iter().skip(skip).take(max).map(|x| {
        let mut v = Value::new_object();
        v.push("lifecycle", name)
            .push("number", x.number)
            .push("first", view.place(x.first))
            .push("last", view.place(x.last))
            .push("lines", x.lines)
            .push("started_by", x.started_by.as_str())
            .push("outcome", x.outcome.as_str())
            .push("marker", x.marker.map(|m| view.place(m)))
            .push("start", x.first_time.map(time_text))
            .push("end", x.last_time.map(time_text))
            .push("duration", x.duration())
            .push("first_uptime", x.first_uptime)
            .push("boot", x.boot);
        v
    });
    let issues = l.findings.iter().map(|f| {
        Value::object([
            ("kind", Value::from(f.kind.as_str())),
            ("at", view.place(f.row)),
            ("count", f.count.into()),
            ("lifecycle", format!("{name}#{}", l.lives.get(f.life).map_or(0, |x| x.number)).into()),
            ("detail", f.detail.as_str().into()),
        ])
    });
    let mut v = Value::object([("lifecycles", Value::Array(lives.collect()))]);
    v.push("issues", Value::Array(issues.collect())).push("summary", format!("{name}: {}", l.summary()));
    if skip.saturating_add(max) < l.lives.len() {
        v.push("runs", l.lives.len() as u64).push("more", (skip + max) as u64);
    }
    v
}

/// A check's result, a row per scope (`overall`, then each lifecycle's):
/// `check --json` and the MCP `checks` tool. `place` says where a row is
/// (the CLI: its number from 1; MCP: [`View::place`]); up to `evidence`
/// pieces of evidence per scope.
pub fn check_rows(r: &crate::check::CheckResult, evidence: usize, place: &dyn Fn(LineNo) -> Value) -> Vec<Value> {
    use crate::check::Verdict;
    let rows = r.scopes.iter().map(|s| {
        let verdict = match &s.verdict {
            Verdict::Ok => Value::from("ok"),
            Verdict::Issue(n) => Value::object([("issue", Value::from(*n))]),
            Verdict::Fact(v) => Value::object([("fact", v.clone().map_or(Value::Null, Value::from))]),
        };
        let evidence = s.evidence.iter().take(evidence).map(|e| {
            Value::object([
                ("lines", Value::Array(e.rows.iter().map(|&row| place(row)).collect())),
                ("note", e.note.as_str().into()),
            ])
        });
        Value::object([
            ("check", Value::from(r.name.as_str())),
            ("kind", r.kind.as_str().into()),
            ("scope", s.scope.label.as_str().into()),
            ("first_line", place(s.scope.from)),
            ("end_line", place(s.scope.to.saturating_sub(1).max(s.scope.from))),
            ("verdict", verdict),
            ("times_go_back", r.times_go_back.into()),
            ("evidence", Value::Array(evidence.collect())),
        ])
    });
    rows.collect()
}

/// What `nerka summary` reports about a view, built here as the other
/// `--json` objects are.
pub struct Report<'a> {
    pub view: &'a View<'a>,
    /// A preset: its name, its filter as written, the rows it keeps.
    pub preset: Option<(&'a str, &'a str, &'a [LineNo])>,
    /// Each lifecycle definition's runs.
    pub lifecycles: &'a [(String, std::sync::Arc<crate::lifecycle::Lifecycles>)],
    /// Each check's result, or why it couldn't run.
    pub checks: &'a [(String, std::result::Result<crate::check::CheckResult, String>)],
    /// Pieces of evidence per result row.
    pub evidence: usize,
}

/// How many results of `checks` are issues (a scope's verdict).
pub fn issue_count(checks: &[(String, std::result::Result<crate::check::CheckResult, String>)]) -> usize {
    use crate::check::Verdict;
    let issues =
        |r: &crate::check::CheckResult| r.scopes.iter().filter(|s| matches!(s.verdict, Verdict::Issue(_))).count();
    checks.iter().filter_map(|(_, r)| r.as_ref().ok()).map(issues).sum()
}

/// `nerka summary --json`: the view (`files`, `format`, `lines`, `time`,
/// `levels`), the `preset` (its filter and how many lines it keeps), the
/// `lifecycles` (each definition's runs, with the preset's lines and the
/// checks' issues in each run, and its findings), the `checks` (each result
/// overall, and each lifecycle where it found something), `errors` and
/// `issues` (how many results are issues).
pub fn report(r: &Report<'_>, progress: &Progress) -> Result<Value> {
    use crate::check::Verdict;
    let (view, source) = (r.view, r.view.source);
    let mut v = Value::new_object();
    v.push("files", view.files.to_vec()).push("format", source.format()).push("lines", source.line_count());
    v.push(
        "time",
        time_span(source).map_or(Value::Null, |(a, b)| {
            Value::object([("first", time_text(a).into()), ("last", time_text(b).into()), ("seconds", (b - a).into())])
        }),
    );
    let (counts, none) = level_counts(source, progress)?;
    let mut levels = Value::new_object();
    for (l, n) in [Level::Fatal, Level::Error, Level::Warn, Level::Notice, Level::Info, Level::Debug, Level::Trace]
        .into_iter()
        .zip(counts.into_iter().rev())
    {
        levels.push(l.as_str(), n);
    }
    levels.push("none", none);
    v.push("levels", levels);
    v.push(
        "preset",
        r.preset.map_or(Value::Null, |(name, filter, rows)| {
            Value::object([("name", name.into()), ("filter", filter.into()), ("lines", (rows.len() as u64).into())])
        }),
    );
    // The issues each check found in each run of a lifecycle.
    let issues_in = |life: &str, number: u32| -> Vec<Value> {
        let mut out = Vec::new();
        for c in r.checks.iter().filter_map(|(_, c)| c.as_ref().ok()) {
            if c.per.as_deref().is_none_or(|p| !p.eq_ignore_ascii_case(life)) {
                continue;
            }
            for s in c.scopes.iter().filter(|s| s.scope.life == Some(number)) {
                if let Verdict::Issue(n) = s.verdict {
                    out.push(Value::object([("check", Value::from(c.name.as_str())), ("count", n.into())]));
                }
            }
        }
        out
    };
    let lifecycles = r.lifecycles.iter().map(|(name, l)| {
        // The preset's rows per run.
        let kept: Option<Vec<u64>> = r.preset.map(|(_, _, rows)| {
            let mut c = vec![0u64; l.lives.len()];
            for &row in rows {
                if let Some((i, _)) = l.at(row) {
                    c[i] += 1;
                }
            }
            c
        });
        let runs = l.lives.iter().enumerate().map(|(i, x)| {
            let mut run = Value::new_object();
            run.push("number", x.number)
                .push("first", view.place(x.first))
                .push("last", view.place(x.last))
                .push("lines", x.lines)
                .push("started_by", x.started_by.as_str())
                .push("outcome", x.outcome.as_str())
                .push("start", x.first_time.map(time_text))
                .push("end", x.last_time.map(time_text))
                .push("duration", x.duration());
            if let Some(k) = &kept {
                run.push("preset_lines", k[i]);
            }
            run.push("issues", Value::Array(issues_in(name, x.number)));
            run
        });
        let findings = l.findings.iter().map(|f| {
            Value::object([
                ("kind", Value::from(f.kind.as_str())),
                ("at", view.place(f.row)),
                ("run", l.lives.get(f.life).map_or(0, |x| x.number).into()),
                ("detail", f.detail.as_str().into()),
            ])
        });
        Value::object([
            ("name", Value::from(name.as_str())),
            ("summary", l.summary().into()),
            ("runs", Value::Array(runs.collect())),
            ("findings", Value::Array(findings.collect())),
        ])
    });
    v.push("lifecycles", Value::Array(lifecycles.collect()));
    let (mut checks, mut errors) = (Vec::new(), Vec::new());
    for (name, c) in r.checks {
        match c {
            Ok(c) => {
                let place = |row: LineNo| view.place(row);
                let rows = check_rows(c, r.evidence, &place);
                // Overall, and each lifecycle where it found something.
                checks.extend(
                    rows.into_iter()
                        .zip(&c.scopes)
                        .enumerate()
                        .filter(|(i, (_, s))| *i == 0 || s.verdict != Verdict::Ok)
                        .map(|(_, (row, _))| row),
                );
            }
            Err(e) => errors.push(Value::object([("check", Value::from(name.as_str())), ("error", e.as_str().into())])),
        }
    }
    v.push("checks", Value::Array(checks));
    if !errors.is_empty() {
        v.push("errors", Value::Array(errors));
    }
    v.push("issues", issue_count(r.checks) as u64);
    Ok(v)
}

/// `bytes` in base64 (RFC 4648, padded): a screenshot's PNG in an answer.
pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextFile;

    #[test]
    fn times_are_rfc3339_in_utc() {
        // 2026-11-07 10:00:00.25 UTC.
        assert_eq!(time_text(1_794_045_600.25), "2026-11-07T10:00:00.250000Z");
        assert_eq!(time_text(3601.5), "01:00:01.500000");
    }

    #[test]
    fn a_line_as_json() {
        let f = TextFile::from_bytes("app.log", b"boot\n2026 [ERROR] net down\n".to_vec());
        let v = line(&f, 1, "app.log", 1, &Fields::default());
        assert_eq!(
            v.to_string(),
            r#"{"file":"app.log","line":2,"time":null,"level":"ERROR","raw":"2026 [ERROR] net down"}"#
        );
        assert_eq!(
            Fields::parse(&["apid".into()], &f).unwrap_err(),
            "no field 'apid': this file has none (plain text: raw and level)"
        );
    }

    #[test]
    fn a_stack_dump_is_hinted_and_records_say_where_they_start() {
        let dump = "SIGQUIT: quit\n\ngoroutine 1 gp=0x1 m=nil [select]:\nmain.f()\n\ngoroutine 2 [chan send]:\nmain.g()\n\ngoroutine 3 [chan send]:\nmain.g()\n";
        let f = TextFile::from_bytes("dump.txt", dump.as_bytes().to_vec());
        let h = hints(&f);
        assert!(
            h[0].starts_with(
                "a Go goroutine dump (3 goroutines from line 3): read as records start=/^goroutine [0-9]/ end=/^$/"
            ),
            "{h:?}"
        );
        assert!(h.iter().any(|x| x.starts_with("no line has a time")), "{h:?}");
        let split = crate::input::records::RecordSplit::parse(r"start=/^goroutine \d/ end=/^$/").unwrap();
        let r = crate::input::records::RecordFile::from_bytes("dump.txt", dump.as_bytes().to_vec(), split);
        // The two lines before the dump stay rows (outside every record:
        // `end=`), then a record per goroutine, ending at its blank line.
        assert_eq!(r.line_count(), 5);
        let files = ["dump.txt".to_owned()];
        let v = View { source: &r, files: &files, compact: true, width: 0, matches: None };
        // Numbered by the file: the record at row 3 starts at line 6.
        assert_eq!(v.place(3).to_string(), r#"{"line":6}"#);
        assert!(hints(&r).iter().all(|x| !x.contains("goroutine dump")), "read as records already");
    }

    /// A time after a file name (LogHub's OpenStack): the hint gives the
    /// profile, and the profile it gives reads the times.
    #[test]
    fn a_time_after_a_word_is_hinted_with_its_profile() {
        let log = "nova-api.log.1 2017-05-16 15:16:01.511 25749 INFO GET /flavors\n\
                   nova-compute.log 2017-05-16 15:16:02.007 2931 INFO Creating image\n\
                   nova-api.log.1 2017-05-16 15:16:03.100 25749 INFO GET /servers\n";
        let f = TextFile::from_bytes("os.log", log.as_bytes().to_vec());
        let h = hints(&f);
        let hint = h.iter().find(|x| x.starts_with("lines start with a time after 1 word")).expect("hinted");
        let spec = hint.split('\'').nth(1).unwrap();
        assert_eq!(spec, r"timed: time /^(?:\S+\s+){1}(?<time>\S+ \S+)/", "{hint}");
        let p = crate::input::profile::Profile::parse_spec(spec).unwrap();
        let t = p.time().read(log.lines().next().unwrap(), crate::time::Zone::Utc, Default::default()).unwrap();
        assert_eq!(time_text(t), "2017-05-16T15:16:01.511000Z");
        assert!(!h.iter().any(|x| x.starts_with("no line has a time")), "{h:?}");
    }

    #[test]
    fn crashes_in_a_server_log_are_hinted_as_crashes() {
        let one = "time=2026-04-02T10:00:00Z level=INFO msg=load\nSIGABRT: abort\nPC=0x1\n\ngoroutine 1 gp=0x1 m=0 [running]:\nmain.f()\n\ngoroutine 2 [select]:\nmain.g()\n\ngoroutine 3 [select]:\nmain.g()\n";
        let f = TextFile::from_bytes("serve.log", one.repeat(2).into_bytes());
        let h = hints(&f);
        assert!(
            h[0].starts_with("2 Go crashes with goroutine dumps (the first at line 2, 6 goroutines in all)"),
            "{h:?}"
        );
        // One dump: read as records.
        let f = TextFile::from_bytes("serve.log", one.into());
        assert!(hints(&f)[0].starts_with("a Go goroutine dump"), "{:?}", hints(&f));
    }

    #[test]
    fn a_long_raw_is_cut_and_its_length_said() {
        let f = TextFile::from_bytes("a.log", format!("{}\nshort\n", "ab".repeat(400)).into_bytes());
        let files = ["a.log".to_owned()];
        let v = View { source: &f, files: &files, compact: true, width: 10, matches: None };
        let fields = Fields::default();
        assert_eq!(v.line(0, &fields).to_string(), r#"{"line":1,"raw":"ababababab…","raw_chars":800}"#);
        assert_eq!(v.line(1, &fields).to_string(), r#"{"line":2,"raw":"short"}"#);
        let v = View { width: 0, ..v };
        assert!(!v.line(0, &fields).to_string().contains("raw_chars"));
    }

    #[test]
    fn entries_over_several_lines_are_hinted_to_read_as_records() {
        let log = "2026/04/16 03:08:41 DEBUG : a\n<xml>\n  <b/>\n</xml>\n2026/04/16 03:08:42 DEBUG : c\n<xml>\n  <d/>\n</xml>\n2026/04/16 03:08:43 DEBUG : e\n<x/>\n<y/>\n";
        let f = TextFile::from_bytes("trace.log", log.as_bytes().to_vec());
        let h = hints(&f);
        assert!(h[0].starts_with("3 of the first 11 lines start with a time"), "{h:?}");
        let spec = h[0].split("records ").nth(1).unwrap().split(' ').next().unwrap();
        let split = crate::input::records::RecordSplit::parse(spec).unwrap();
        let r = crate::input::records::RecordFile::from_bytes("trace.log", log.as_bytes().to_vec(), split);
        assert_eq!(r.line_count(), 3, "the hint's split makes an entry a record");
    }

    /// `@line`: a row's line in its own file, in a view of several files.
    #[test]
    fn at_line_is_the_line_in_its_own_file() {
        let dir = std::env::temp_dir().join(format!("nerka-at-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.log"), dir.join("b.log"));
        std::fs::write(&a, "a1\na2\na3\n").unwrap();
        std::fs::write(&b, "b1\nb2\n").unwrap();
        let v = crate::open_many(&[a, b], &crate::OpenOptions::default(), &Progress::new()).unwrap();
        let signals = crate::Signals::default().for_source(&*v);
        let rows = |q: &str| {
            let q = crate::Query::compile_in(q, v.schema(), &signals).unwrap();
            crate::search(&*v, &crate::Filter::Query(q), &Progress::new()).unwrap().lines
        };
        assert_eq!(rows("@line == 2"), [1, 4], "a2 and b2");
        assert_eq!(rows("file == b.log AND @line >= 2"), [4]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_uptime_at_line_starts_is_hinted_with_its_profile() {
        let log = "[ 2088.354600]~DLT~  587~NOTICE   ~Starting
[ 2088.354705]~DLT~  587~INFO     ~main()
[ 2089.1]~DLT~  587~INFO     ~x
";
        let f = TextFile::from_bytes("gw.log", log.as_bytes().to_vec());
        let h = hints(&f);
        assert_eq!(h.len(), 1, "{h:?}");
        assert!(h[0].contains("--profile 'uptime: time /^.[ ]*(?<time>[0-9]+[.][0-9]+)/; numbers s'"), "{h:?}");
    }

    #[test]
    fn base64_as_rfc_4648() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (a, b) in cases {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }

    #[test]
    fn levels_are_counted() {
        let f = TextFile::from_bytes("app.log", b"[INFO] a\n[ERROR] b\nc\n[ERROR] d\n".to_vec());
        let (c, none) = level_counts(&f, &Progress::new()).unwrap();
        assert_eq!((c[Level::Info as usize], c[Level::Error as usize], none), (1, 2, 1));
    }
}
