//! A source wrapping others answers every row as the source it wraps
//! answers the line the row stands for (review 2026-11-28 R6:
//! `wrappers_tests` checks that each [`LogSource`] method is forwarded; this
//! checks what the forwarding answers). For each wrapper ([`Concat`] and its
//! parts' views, [`Merged`], [`Timed`]) over realistic inputs, every row is
//! compared, method by method, with the wrapped source's own answer at the
//! mapped line; a difference says which method, which row and which line.

use super::concat::Concat;
use super::dlt::writer::{Msg, Value};
use super::merged::Merged;
use super::profile::{Profile, Why};
use super::records::{RecordFile, RecordSplit};
use super::timed::Timed;
use super::{LogSource, OpenOptions};
use crate::event::FieldId;
use crate::{DltFile, LineNo, Progress, TextFile};

/// 2025-10-17 10:00:00 UTC.
const T0: f64 = 1_760_695_200.0;

/// Multi-line records, each starting with a date.
const RECORDS: &str = "2025-10-17 10:00:01 INFO a one\n  cont 1\n2025-10-17 10:00:04 ERROR a two\n  cont 2\n  cont 3\n\
                       2025-10-17 10:00:06 WARN a three\n";

/// Lines of a file read as lines (a level in each, the last without a line
/// end, one of invalid UTF-8).
const PLAIN: &[u8] = b"[INFO] plain one\n[ERROR] plain \xff two timeout\n[WARN] last, no newline";

/// A text file with a time on most lines.
const LOG: &str = "header without a time\n\
                   2025-10-17 10:00:01.500 INFO start\n\
                   2025-10-17 10:00:03 ERROR failed\n\
                   \tat frame one\n\
                   \tat frame two\n\
                   2025-10-17 10:00:05 WARN done\n";

fn split() -> RecordSplit {
    RecordSplit::parse(r"start=/^\d{4}-/").unwrap()
}

fn records(name: &str) -> Box<dyn LogSource> {
    Box::new(RecordFile::from_bytes(name, RECORDS.as_bytes().to_vec(), split()))
}

fn plain(name: &str) -> Box<dyn LogSource> {
    Box::new(TextFile::from_bytes(name, PLAIN.to_vec()))
}

fn log(name: &str) -> Box<dyn LogSource> {
    Box::new(TextFile::from_bytes(name, LOG.as_bytes().to_vec()))
}

/// `inner` read with the built-in profile (a time on each line), moved by `offset`.
fn timed_text(inner: Box<dyn LogSource>, offset: f64) -> Box<dyn LogSource> {
    let t = Timed::text(inner, &Profile::builtin(), Why::Default, offset, &Progress::new()).unwrap();
    Box::new(t)
}

/// A DLT file of `(seconds after T0, apid, text)` messages, each with an uptime.
fn dlt(name: &str, msgs: &[(u32, &str, &str)]) -> Box<dyn LogSource> {
    Box::new(DltFile::from_bytes(name, dlt_bytes(msgs)))
}

fn dlt_bytes(msgs: &[(u32, &str, &str)]) -> Vec<u8> {
    let mut buf = Vec::new();
    for (i, (secs, apid, text)) in msgs.iter().enumerate() {
        let level = if i % 2 == 0 { crate::Level::Warn } else { crate::Level::Error };
        let mut m = Msg::log(level, "ECU1", apid, "CTX", vec![Value::Str((*text).into()).into()]);
        m.secs = T0 as u32 + secs;
        m.timestamp = Some(1000 * (i as u32 + 1) + 7);
        m.encode(&mut buf);
    }
    buf
}

const DLT_A: &[(u32, &str, &str)] = &[(2, "AAA", "a0 v=1"), (5, "AAA", "a1 v=3"), (9, "AAA", "a2 v=5")];
const DLT_B: &[(u32, &str, &str)] =
    &[(3, "BBB", "b0"), (8, "BBB", "b1 v=4"), (4, "BBB", "b2 goes back"), (10, "BBB", "b3")];

/// What to compare of a wrapper's row with the wrapped source's line.
#[derive(Default, Clone)]
struct Cmp {
    /// The rows' bytes, text and cells are the part's own (a view that
    /// draws other kinds in one layout changes them).
    bytes: bool,
    /// Added to the part's times.
    shift: f64,
    /// The wrapper answers anchors as the part does.
    anchors: bool,
    /// The wrapper answers the part's buffer: offsets and line starts.
    buffer: bool,
    /// The wrapper's `raw` is its row as shown, not the part's `raw` (a
    /// table whose time cells an offset moved).
    raw_is_row: bool,
    /// The wrapper's field id for each of the part's, by name.
    fields: Vec<(FieldId, FieldId)>,
}

impl Cmp {
    /// What the whole has of the part's fields: those of the same names.
    fn by_name(mut self, whole: &dyn LogSource, part: &dyn LogSource) -> Cmp {
        for (pid, d) in part.schema().iter().enumerate() {
            if let Some(wid) = whole.schema().iter().position(|w| w.name == d.name) {
                self.fields.push((wid, pid));
            }
        }
        self
    }
}

/// Every method of `whole` at `row` against `part` at `line`: what differs
/// is added to `out`, with the method's name.
fn compare(
    what: &str,
    whole: &dyn LogSource,
    row: LineNo,
    part: &dyn LogSource,
    line: LineNo,
    c: &Cmp,
    out: &mut Vec<String>,
) {
    let mut same = |method: &str, a: String, b: String| {
        if a != b {
            out.push(format!("{what}: {method}: row {row}: {a} but line {line} of the part: {b}"));
        }
    };
    macro_rules! eq {
        ($method:expr, $a:expr, $b:expr) => {
            same($method, format!("{:?}", $a), format!("{:?}", $b))
        };
    }
    if c.raw_is_row {
        eq!("raw_bytes is line_bytes", whole.raw_bytes(row), whole.line_bytes(row));
    } else {
        eq!("raw_bytes", whole.raw_bytes(row), part.raw_bytes(line));
    }
    if c.bytes {
        eq!("line_bytes", whole.line_bytes(row), part.line_bytes(line));
        eq!("line_text", whole.line_text(row), part.line_text(line));
        eq!("line_detail", whole.line_detail(row), part.line_detail(line));
    } else {
        // Drawn in the view's layout: not the part's, but one row all the same.
        eq!(
            "line_text is line_bytes",
            whole.line_text(row),
            whole.line_bytes(row).map(|b| String::from_utf8_lossy(&b).into_owned())
        );
        // The cells keep a record's line breaks, which the text flattens.
        eq!(
            "line_detail is the cells",
            whole.line_detail(row).map(|d| d.join("\t").replace('\n', " ")),
            whole.line_text(row)
        );
    }
    eq!("file_line", whole.file_line(row), part.file_line(line));
    eq!("line_in_file", whole.line_in_file(row), part.line_in_file(line));
    for &(wid, pid) in &c.fields {
        let name = &part.schema()[pid].name;
        eq!(&format!("field({name})"), whole.field(row, wid), part.field(line, pid));
    }
    // A view of several kinds gives the text rows the level found in them.
    if c.bytes || part.supplied_level(line).is_some() {
        eq!("supplied_level", whole.supplied_level(row), part.supplied_level(line));
    }
    eq!("time", whole.time(row), part.time(line).map(|t| t + c.shift));
    eq!("own_time", whole.own_time(row), part.own_time(line).map(|t| t + c.shift));
    eq!("uptime", whole.uptime(row), part.uptime(line));
    eq!("argument(0)", whole.argument(row, 0), part.argument(line, 0));
    if c.anchors {
        eq!("anchor", whole.anchor(row), part.anchor(line));
        // The anchor finds the row again, by its offset too. (Only records
        // hold a line anchored in another reading of the file: the other
        // sources leave `line_holding` to the default, and so do their
        // wrappers.)
        if let Some(a) = whole.anchor(row) {
            eq!("line_holding(anchor)", whole.line_holding(&a), part.line_holding(&a).map(|_| row));
            if let Some(o) = a.offset {
                eq!("lines_at(offset)", whole.lines_at(&[o]), vec![Some(row)]);
            }
        }
    }
    if c.buffer && part.contiguous().is_some() {
        eq!("contiguous", whole.contiguous().is_some(), true);
        eq!("line_start", whole.line_start(row), part.line_start(line));
        eq!("line_of_offset(line_start)", whole.line_of_offset(whole.line_start(row)), row);
    }
}

/// Whole-level answers: counts, times and the files' places.
fn compare_whole(what: &str, whole: &dyn LogSource, parts: &[&dyn LogSource], out: &mut Vec<String>) {
    let total: LineNo = parts.iter().map(|p| p.line_count()).sum();
    if whole.line_count() != total {
        out.push(format!("{what}: line_count {} but the parts' sum {total}", whole.line_count()));
    }
    let any = parts.iter().any(|p| p.has_time());
    if whole.has_time() != any {
        out.push(format!("{what}: has_time {} but the parts' any {any}", whole.has_time()));
    }
    // Past the last row there is nothing.
    if whole.line_bytes(total).is_some() || whole.line_text(total).is_some() || whole.time(total).is_some() {
        out.push(format!("{what}: an answer for the row after the last"));
    }
}

/// The `part_files` a view of `parts` has.
fn places(parts: &[&dyn LogSource]) -> Vec<(LineNo, LineNo)> {
    let mut first = 0;
    parts
        .iter()
        .map(|p| {
            let f = (first, p.line_count());
            first += p.line_count();
            f
        })
        .collect()
}

fn assert_none_differ(out: Vec<String>) {
    assert!(out.is_empty(), "{} differences:\n{}", out.len(), out.join("\n"));
}

/// A records file, a text file and another: one kind, one view.
fn kinds_of_text() -> Vec<Box<dyn LogSource>> {
    vec![records("r.log"), plain("p.log"), Box::new(TextFile::from_bytes("q.log", b"one\ntwo\n".to_vec()))]
}

/// Text and DLT in one view: the text has times from a profile.
fn mixed_parts() -> Vec<Box<dyn LogSource>> {
    vec![timed_text(records("r.log"), 0.0), dlt("a.dlt", DLT_A), timed_text(log("l.log"), 0.0)]
}

/// Which part and line a row of a view is, from its `part_files`.
fn locate(whole: &dyn LogSource, row: LineNo) -> (usize, LineNo) {
    let files = whole.part_files();
    let k = files.iter().rposition(|&(first, n)| first <= row && row < first + n).expect("a row of a part");
    (k, row - files[k].0)
}

/// `whole` (a view of `alone`, the same files made apart) answers each row
/// as its part does.
fn check_concat(what: &str, whole: &dyn LogSource, alone: &[Box<dyn LogSource>], bytes: bool) {
    let mut out = Vec::new();
    let refs: Vec<&dyn LogSource> = alone.iter().map(|p| p.as_ref()).collect();
    compare_whole(what, whole, &refs, &mut out);
    assert_eq!(whole.part_files(), places(&refs), "{what}: part_files");
    let mut compared = 0;
    for row in 0..whole.line_count() {
        let (k, l) = locate(whole, row);
        let c = Cmp { bytes, ..Cmp::default() }.by_name(whole, alone[k].as_ref());
        compared += c.fields.len();
        compare(&format!("{what} part {k}"), whole, row, alone[k].as_ref(), l, &c, &mut out);
    }
    assert!(compared > 0, "{what}: no field was compared");
    assert_none_differ(out);
}

/// A view of records, text and text: each row is its part's line (bytes,
/// text, cells, file lines, fields by name, level, times, uptime, argument).
#[test]
fn a_view_of_files_answers_each_row_as_its_part_does() {
    let whole = Concat::new(kinds_of_text()).unwrap();
    assert!(!whole.is_mixed());
    assert_eq!(whole.line_count(), 3 + 3 + 2);
    // The records' rows are records; the others' rows are their lines.
    assert_eq!(whole.file_line(1), Some(2));
    assert_eq!(whole.file_line(3), None);
    assert_eq!(whole.line_in_file(1), 2);
    assert_eq!(whole.line_in_file(5), 2, "the plain file's third line, row 5");
    assert!(!whole.has_time());
    check_concat("concat", &whole, &kinds_of_text(), true);
}

/// Text with times beside DLT (the mixed layout): what isn't drawn anew
/// (`raw`, fields, times, levels, uptime, file lines) is the part's.
#[test]
fn a_mixed_view_answers_each_row_as_its_part_does() {
    let whole = Concat::new(mixed_parts()).unwrap();
    assert!(whole.is_mixed() && whole.has_time());
    check_concat("mixed concat", &whole, &mixed_parts(), false);
}

/// Each part's view (`parts()`): everything as the part itself answers, with
/// the whole's fields; its anchors find its lines again, by their offsets too.
#[test]
fn the_views_of_the_parts_answer_as_the_parts_do() {
    for (what, make, bytes) in
        [("text views", kinds_of_text as fn() -> Vec<Box<dyn LogSource>>, true), ("mixed views", mixed_parts, false)]
    {
        let whole = Concat::new(make()).unwrap();
        let alone = make();
        let views = whole.parts().unwrap();
        assert_eq!(views.len(), alone.len());
        let mut out = Vec::new();
        for (k, (view, part)) in views.iter().zip(&alone).enumerate() {
            let (view, part) = (view.source.as_ref(), part.as_ref());
            assert_eq!(view.line_count(), part.line_count(), "{what} {k}");
            assert_eq!(view.has_time(), part.has_time(), "{what} {k}");
            assert_eq!(view.name(), part.name(), "{what} {k}");
            assert_eq!(views[k].first, whole.part_files()[k].0, "{what} {k}");
            let c = Cmp { bytes, anchors: true, buffer: true, ..Cmp::default() }.by_name(view, part);
            for l in 0..part.line_count() {
                compare(&format!("{what} view {k}"), view, l, part, l, &c, &mut out);
                // The view's row is the whole's row at its place.
                let row = views[k].first + l;
                for (m, a, b) in [
                    ("line_bytes", format!("{:?}", view.line_bytes(l)), format!("{:?}", whole.line_bytes(row))),
                    ("line_detail", format!("{:?}", view.line_detail(l)), format!("{:?}", whole.line_detail(row))),
                    (
                        "supplied_level",
                        format!("{:?}", view.supplied_level(l)),
                        format!("{:?}", whole.supplied_level(row)),
                    ),
                ] {
                    if a != b {
                        out.push(format!("{what} view {k}: {m} line {l}: {a} but the whole's row {row}: {b}"));
                    }
                }
            }
            // All offsets at once, in one pass: the lines they start.
            let offsets: Vec<u64> = (0..part.line_count()).filter_map(|l| part.anchor(l)?.offset).collect();
            let found = view.lines_at(&offsets);
            assert_eq!(found, part.lines_at(&offsets), "{what} {k}");
            if !offsets.is_empty() {
                assert!(found.iter().all(Option::is_some), "{what} {k}: {found:?}");
            }
        }
        assert_none_differ(out);
    }
}

/// Several files' lines by time: through `reordered()` each row is the line
/// of the files' view it maps to, and answers as it does; rows are in time
/// order and the maps agree.
#[test]
fn merged_rows_answer_as_the_lines_they_map_to() {
    let make =
        || Concat::new(vec![dlt("a.dlt", DLT_A), dlt("b.dlt", DLT_B), timed_text(records("r.log"), 0.0)]).unwrap();
    let m = Merged::new(make(), &Progress::new()).unwrap();
    let alone = make();
    let r = m.reordered().expect("rows are another source's lines");
    let mut out = Vec::new();
    compare_whole("merged", &m, &[&alone], &mut out);
    let mut times = Vec::new();
    for row in 0..m.line_count() {
        let line = r.line_of[row as usize];
        assert_eq!(r.row_of[line as usize], row);
        // Against the source it reorders, and against one made apart.
        let c = Cmp { bytes: true, anchors: true, ..Cmp::default() }.by_name(&m, r.inner);
        compare("merged vs its source", &m, row, r.inner, line, &c, &mut out);
        let c = Cmp { bytes: true, anchors: true, ..Cmp::default() }.by_name(&m, &alone);
        compare("merged vs the files", &m, row, &alone, line, &c, &mut out);
        times.push(m.time(row).unwrap());
    }
    assert_none_differ(out);
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "in time order: {times:?}");
    // `file_line` and `line_in_file`: those of the file the line is in.
    let parts = alone.parts().unwrap();
    for row in 0..m.line_count() {
        let line = r.line_of[row as usize];
        let k = parts.iter().rposition(|p| p.first <= line).unwrap();
        let (src, l) = (parts[k].source.as_ref(), line - parts[k].first);
        assert_eq!(m.line_in_file(row), src.line_in_file(l), "row {row}");
        assert_eq!(m.file_line(row), src.file_line(l), "row {row}");
    }
}

/// One file sorted by time ([`Merged::sorted`]): the rows are its lines in
/// time order, and a bookmark's anchor finds its row again.
#[test]
fn a_sorted_file_answers_as_its_lines_do() {
    let make = || dlt("b.dlt", DLT_B);
    let m = Merged::sorted(make(), &Progress::new()).unwrap();
    let alone = make();
    let r = m.reordered().unwrap();
    let mut out = Vec::new();
    compare_whole("sorted", &m, &[alone.as_ref()], &mut out);
    let mut times = Vec::new();
    let c = Cmp { bytes: true, anchors: true, ..Cmp::default() }.by_name(&m, alone.as_ref());
    for row in 0..m.line_count() {
        compare("sorted", &m, row, alone.as_ref(), r.line_of[row as usize], &c, &mut out);
        times.push(m.time(row).unwrap());
    }
    assert_none_differ(out);
    assert_eq!(times, [3.0, 4.0, 8.0, 10.0].map(|s| T0 + s), "b2 (4) goes before b1 (8)");
    // The same for records: `file_line` is the record's first line.
    let recs = Merged::sorted(timed_text(records("r.log"), 0.0), &Progress::new()).unwrap();
    let inner = timed_text(records("r.log"), 0.0);
    let line_of = recs.reordered().unwrap().line_of;
    let c = Cmp { bytes: true, anchors: true, ..Cmp::default() }.by_name(&recs, inner.as_ref());
    let mut out = Vec::new();
    for row in 0..recs.line_count() {
        compare("sorted records", &recs, row, inner.as_ref(), line_of[row as usize], &c, &mut out);
    }
    assert_none_differ(out);
    assert_eq!(recs.file_line(1), Some(2));
}

/// Files on disk opened as a view: a records file and a text file in the
/// given order; DLT files merged by time.
#[test]
fn views_of_files_on_disk_answer_as_their_files_do() {
    let dir = std::env::temp_dir().join(format!("nerka-wrappers-behave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (r, p) = (dir.join("r.log"), dir.join("p.log"));
    std::fs::write(&r, RECORDS).unwrap();
    std::fs::write(&p, PLAIN).unwrap();
    let (a, b) = (dir.join("a.dlt"), dir.join("b.dlt"));
    std::fs::write(&a, dlt_bytes(DLT_A)).unwrap();
    std::fs::write(&b, dlt_bytes(DLT_B)).unwrap();
    let options = OpenOptions { records_for: vec![(r.clone(), split())], ..OpenOptions::default() };
    let open = |paths: &[std::path::PathBuf], merge: bool| {
        super::concat::open_view(paths, &options, merge, &Progress::new()).unwrap().0
    };
    let alone = vec![open(std::slice::from_ref(&r), false), open(std::slice::from_ref(&p), false)];
    let whole = open(&[r.clone(), p.clone()], false);
    assert!(whole.file_line(0).is_some(), "records on disk");
    check_concat("disk concat", whole.as_ref(), &alone, true);
    let views = whole.parts().unwrap();
    let mut out = Vec::new();
    for (k, v) in views.iter().enumerate() {
        let c = Cmp { bytes: true, anchors: true, buffer: true, ..Cmp::default() }
            .by_name(v.source.as_ref(), alone[k].as_ref());
        for l in 0..alone[k].line_count() {
            compare(&format!("disk view {k}"), v.source.as_ref(), l, alone[k].as_ref(), l, &c, &mut out);
        }
    }
    assert_none_differ(out);
    // Two DLT files merged: every row is a line of the files' view.
    let merged = open(&[a.clone(), b.clone()], true);
    let files = open(&[a, b], false);
    let re = merged.reordered().expect("merged by time");
    let c = Cmp { bytes: true, anchors: true, ..Cmp::default() }.by_name(merged.as_ref(), files.as_ref());
    let mut out = Vec::new();
    for row in 0..merged.line_count() {
        compare("disk merged", merged.as_ref(), row, files.as_ref(), re.line_of[row as usize], &c, &mut out);
    }
    assert_none_differ(out);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A text file with a profile and an offset: bytes, text and anchors are
/// the file's; times are the profile's, moved by the offset.
#[test]
fn a_timed_file_answers_as_its_inner_does() {
    let offset = 3600.5;
    let whole = timed_text(log("a.log"), offset);
    let at_zero = timed_text(log("a.log"), 0.0);
    let text = log("a.log");
    assert!(whole.has_time());
    let mut out = Vec::new();
    for row in 0..whole.line_count() {
        // The file as text has no time column: its bytes are the line's
        // (its times are none: compared below).
        let c = Cmp { bytes: true, anchors: true, buffer: true, ..Cmp::default() };
        compare("timed vs the text", whole.as_ref(), row, text.as_ref(), row, &c, &mut out);
        // The profile's times, moved.
        let c = Cmp { shift: offset, ..c };
        compare("timed vs zero offset", whole.as_ref(), row, at_zero.as_ref(), row, &c, &mut out);
    }
    // The text has no times: only those differ from it.
    let (times, rest): (Vec<_>, Vec<_>) = out
        .into_iter()
        .partition(|d| d.starts_with("timed vs the text: time:") || d.starts_with("timed vs the text: own_time:"));
    assert_none_differ(rest);
    assert!(!times.is_empty(), "the text has no times and the timed file has");
    assert_eq!(whole.time(2), Some(T0 + 3.0 + offset));
    assert_eq!(whole.time(0), Some(T0 + 1.5 + offset), "before the first time: the first");
    assert_eq!(whole.own_time(0), None);
    assert_eq!(whole.own_time(3), None, "a continuation has no time of its own");
    assert_eq!(whole.contiguous(), text.contiguous());
    assert!(whole.contiguous().is_some());
}

/// Records with times and a shifted DLT: file lines pass through, and a
/// shifted DLT's fields, levels and uptime are the file's.
#[test]
fn timed_records_and_a_shifted_dlt_answer_as_their_inner_does() {
    let inner = records("r.log");
    let whole = timed_text(records("r.log"), -7.0);
    let at_zero = timed_text(records("r.log"), 0.0);
    let c = Cmp { bytes: true, anchors: true, buffer: true, ..Cmp::default() }.by_name(whole.as_ref(), inner.as_ref());
    let mut out = Vec::new();
    for row in 0..whole.line_count() {
        compare("timed records", whole.as_ref(), row, inner.as_ref(), row, &c, &mut out);
        let c = Cmp { shift: -7.0, ..c.clone() };
        compare("timed records vs zero offset", whole.as_ref(), row, at_zero.as_ref(), row, &c, &mut out);
    }
    // The records have no times of their own: only those differ.
    let (_, rest): (Vec<_>, Vec<_>) = out
        .into_iter()
        .partition(|d| d.starts_with("timed records: time:") || d.starts_with("timed records: own_time:"));
    assert_none_differ(rest);
    assert_eq!(whole.own_time(1), Some(T0 + 4.0 - 7.0));
    assert_eq!(whole.file_line(1), Some(2));

    // Shifted by nothing: the file's own bytes, and its buffer where it has one.
    let d = dlt("a.dlt", DLT_A);
    let same = Timed::shifted(dlt("a.dlt", DLT_A), 0.0);
    let moved = Timed::shifted(dlt("a.dlt", DLT_A), 120.0);
    assert_eq!(same.contiguous().is_some(), d.contiguous().is_some());
    let mut out = Vec::new();
    for row in 0..d.line_count() {
        let c = Cmp { bytes: true, anchors: true, buffer: true, ..Cmp::default() }.by_name(&same, d.as_ref());
        compare("shifted by 0", &same, row, d.as_ref(), row, &c, &mut out);
        // Moved: everything but the time cell and the times.
        let c = Cmp { bytes: false, shift: 120.0, anchors: true, raw_is_row: true, ..Cmp::default() }
            .by_name(&moved, d.as_ref());
        compare("shifted by 120 s", &moved, row, d.as_ref(), row, &c, &mut out);
        // The time cell is the moved time; the other cells are the file's.
        let (a, b) = (moved.line_detail(row).unwrap(), d.line_detail(row).unwrap());
        assert_eq!(a[1..], b[1..], "row {row}");
        assert_ne!(a[0], b[0], "row {row}");
    }
    assert_none_differ(out);
}
