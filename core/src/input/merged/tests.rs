use super::*;
use crate::engine::search::tests::run_on;
use crate::engine::within::{Path, SearchSet, search_within_path};
use crate::input::dlt::writer::{Msg, Value};
use crate::signal::{SignalDef, Signals};
use crate::{Bookmarks, DltFile, Filter, Matcher, MatcherOptions, Query};
use std::sync::Arc;

/// A DLT file of `(seconds, apid, text)` messages, in that order.
fn dlt(name: &str, msgs: &[(u32, &str, &str)]) -> Box<dyn LogSource> {
    let mut buf = Vec::new();
    for (secs, apid, text) in msgs {
        let mut m = Msg::log(crate::Level::Warn, "ECU1", apid, "CTX", vec![Value::Str((*text).into()).into()]);
        m.secs = *secs;
        m.encode(&mut buf);
    }
    Box::new(DltFile::from_bytes(name, buf))
}

/// File a: 10, 30, 50. File b: 20, 40, 35 (goes back), 60.
fn merged() -> Merged {
    let a = dlt("a.dlt", &[(10, "AAA", "a0 v=1"), (30, "AAA", "a1 v=3"), (50, "AAA", "a2 v=5")]);
    let b = dlt("b.dlt", &[(20, "BBB", "b0"), (40, "BBB", "b1 v=4"), (35, "BBB", "b2"), (60, "BBB", "b3 v=6")]);
    Merged::new(Concat::new(vec![a, b]).unwrap(), &Progress::new()).unwrap()
}

fn texts(s: &dyn LogSource) -> Vec<String> {
    (0..s.line_count())
        .map(|r| {
            let t = s.line_text(r).unwrap().into_owned();
            t.rsplit('\t').next().unwrap().split(' ').next().unwrap().to_owned()
        })
        .collect()
}

fn q(s: &dyn LogSource, nfd: &str) -> Filter {
    Filter::Query(Query::compile_for(nfd, s.schema()).unwrap_or_else(|e| panic!("{nfd}: {e}")))
}

/// Owner, 2026-11-15: merged files are in `@time` order, lines whose times
/// go back in their file too (it kept each file's own order, and real
/// captures came out unsorted).
#[test]
fn lines_of_several_files_are_sorted_by_time() {
    let m = merged();
    // b2 (35) goes before b1 (40), though its file has it after.
    assert_eq!(texts(&m), ["a0", "b0", "a1", "b2", "b1", "a2", "b3"]);
    assert_eq!(m.time(3), Some(35.0));
    let times: Vec<f64> = (0..m.line_count()).map(|r| m.time(r).unwrap()).collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
    // One time: the files in the order given, then each file's order.
    let a = dlt("a.dlt", &[(10, "AAA", "a0"), (10, "AAA", "a1")]);
    let b = dlt("b.dlt", &[(5, "BBB", "b0"), (10, "BBB", "b1"), (10, "BBB", "b2")]);
    let tie = Merged::new(Concat::new(vec![a, b]).unwrap(), &Progress::new()).unwrap();
    assert_eq!(texts(&tie), ["b0", "a0", "a1", "b1", "b2"]);
    assert!(m.format().ends_with("merged by time"), "{}", m.format());
    let r = m.reordered().unwrap();
    for row in 0..m.line_count() {
        assert_eq!(r.row_of[r.line_of[row as usize] as usize], row);
    }
    // Fields come from the line's own file.
    let file = m.schema().iter().position(|d| d.name == "file").unwrap();
    assert!(matches!(m.field(1, file), Some(FieldValue::Str(f)) if &*f == b"b.dlt"));
}

#[test]
fn filters_scan_the_files_and_map_the_rows_fast_and_naive_alike() {
    let m = merged();
    // A regex and a field query take the files' own path, mapped to rows.
    let re = Filter::Regex(Matcher::new("v=", MatcherOptions::default()).unwrap());
    assert_eq!(run_on(&m, &re), [0, 2, 4, 5, 6]);
    assert_eq!(run_on(&m, &q(&m, "apid == BBB AND NOT /b2/")), [1, 4, 6]);
    assert_eq!(run_on(&m, &q(&m, "file == a.dlt")), [0, 2, 5]);
    // A search inside a filter's rows, by both paths.
    let set = SearchSet { include: vec![q(&m, "/v=/"), q(&m, "apid == AAA")], exclude: vec![] };
    let within = [1, 2, 3, 4];
    let scan = search_within_path(&m, Some(&within), &set, &Progress::new(), Path::Scan).unwrap();
    let per = search_within_path(&m, Some(&within), &set, &Progress::new(), Path::PerLine).unwrap();
    assert_eq!(scan, per);
    assert_eq!(scan.lines, [2, 4]);
}

#[test]
fn signal_states_follow_the_rows_across_files() {
    let m = merged();
    let mut signals = Signals::default();
    signals.set(SignalDef::parse_spec("v=/v=(?<v>\\d+)/").unwrap());
    let f = |nfd: &str| Filter::Query(Query::compile_in(nfd, m.schema(), &signals).unwrap());
    // b0 (row 1) holds a0's v=1; b2 (row 3) holds a1's v=3.
    assert_eq!(run_on(&m, &f("@v == 1")), [0, 1]);
    assert_eq!(run_on(&m, &f("@v >= 4 AND apid == BBB")), [4, 6]);
    assert_eq!(run_on(&m, &f("@v.changed")), [0, 2, 4, 5, 6]);
    // `@time` from the files, in row order.
    let mut t = Signals::default().for_source(&m);
    t.set(SignalDef::parse_spec("v=/v=(?<v>\\d+)/").unwrap());
    let g = Filter::Query(Query::compile_in("@time >= 35 AND @time < 50", m.schema(), &t).unwrap());
    assert_eq!(run_on(&m, &g), [3, 4]);
}

#[test]
fn bookmarks_are_rows_and_anchors_find_them_again() {
    let m = merged();
    let mut marks = Bookmarks::default();
    marks.toggle(3);
    let marks = Arc::new(marks);
    let f = Filter::Query(Query::compile_for("bookmark OR /a0/", m.schema()).unwrap().with_bookmarks(&marks));
    assert_eq!(run_on(&m, &f), [0, 3]);
    // Saved per file: through the files' lines (`reordered`), not rows.
    let r = m.reordered().unwrap();
    let per_file = marks.remapped(|row| r.line_of[row as usize]);
    assert!(per_file.contains(5), "b2 is line 2 of b, line 5 of the files");
    assert_eq!(per_file.remapped(|l| r.row_of[l as usize]), *marks);
}

#[test]
fn opening_merged_falls_back_where_times_are_missing() {
    let dir = std::env::temp_dir().join(format!("nerka-merged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write_dlt = |name: &str, msgs: &[(u32, &str)]| {
        let mut buf = Vec::new();
        for (secs, text) in msgs {
            let mut m = Msg::log(crate::Level::Warn, "ECU1", "APP", "CTX", vec![Value::Str((*text).into()).into()]);
            m.secs = *secs;
            m.encode(&mut buf);
        }
        let p = dir.join(name);
        std::fs::write(&p, buf).unwrap();
        p
    };
    let late = write_dlt("late.dlt", &[(20, "l0"), (40, "l1")]);
    let early = write_dlt("early.dlt", &[(10, "e0"), (30, "e1")]);
    let (p, o) = (Progress::new(), crate::OpenOptions::default());
    let (s, order) = crate::open_merged_by_time(&[late.clone(), early.clone()], &o, &p).unwrap();
    assert_eq!(order, [early.clone(), late.clone()]);
    assert_eq!(texts(&*s), ["e0", "l0", "e1", "l1"]);
    // A file without lines (a capture with none of the protocols read)
    // doesn't keep the others from being merged: it goes last (owner,
    // 2026-11-15: one such file left a view of seven unmerged).
    let empty = dir.join("none.pcap");
    // A pcap's header and no packets.
    let mut header = 0xA1B2_C3D4u32.to_le_bytes().to_vec();
    header.extend_from_slice(&[2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 1, 0, 0, 0]);
    std::fs::write(&empty, header).unwrap();
    let three = [late.clone(), empty.clone(), early.clone()];
    let (s, order) = crate::open_merged_by_time(&three, &o, &p).unwrap();
    assert!(s.reordered().is_some(), "merged");
    assert_eq!(order, [early.clone(), late.clone(), empty.clone()]);
    assert_eq!(texts(&*s), ["e0", "l0", "e1", "l1"]);
    let names = ["late", "none", "early"];
    let opened: Vec<Box<dyn LogSource>> =
        three.iter().map(|f| crate::open_with(f.to_str().unwrap(), &o, &p).unwrap()).collect();
    assert!(crate::without_times(names.iter().copied().zip(opened.iter().map(|s| &**s))).is_empty());
    // One file: itself.
    let (one, _) = crate::open_merged_by_time(std::slice::from_ref(&late), &o, &p).unwrap();
    assert!(one.reordered().is_none());
    // Text files have no times: one after another.
    let (a, b) = (dir.join("a.log"), dir.join("b.log"));
    std::fs::write(&a, "one\n").unwrap();
    std::fs::write(&b, "two\n").unwrap();
    let (s, _) = crate::open_merged_by_time(&[b, a], &o, &p).unwrap();
    assert!(s.reordered().is_none());
    assert_eq!(s.line_text(0).unwrap(), "two");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn one_file_sorted_by_time_moves_lines_that_go_back() {
    // 20, 40, 35 (goes back), 35 (same time: kept in order), 60.
    let b = dlt("b.dlt", &[(20, "B", "b0"), (40, "B", "b1"), (35, "B", "b2"), (35, "B", "b3"), (60, "B", "b4")]);
    let s = Merged::sorted(b, &Progress::new()).unwrap();
    assert_eq!(texts(&s), ["b0", "b2", "b3", "b1", "b4"]);
    assert!(s.format().ends_with("sorted by time"), "{}", s.format());
    let r = s.reordered().unwrap();
    assert_eq!(r.line_of, [0, 2, 3, 1, 4]);
    assert_eq!(r.row_of, [0, 3, 1, 2, 4]);
    // Filters scan the file and map its lines to rows, fast and naive alike.
    assert_eq!(run_on(&s, &q(&s, "/b1/ OR /b3/")), [2, 3]);
    let re = Filter::Regex(Matcher::new("b[24]", MatcherOptions::default()).unwrap());
    assert_eq!(run_on(&s, &re), [1, 4]);
}

#[test]
fn sorting_a_file_without_times_leaves_it_as_it_is() {
    let text: Box<dyn LogSource> = Box::new(crate::TextFile::from_bytes("a.log", b"two\none\n".to_vec()));
    let s = crate::sort_by_time(text, &Progress::new()).unwrap();
    assert!(s.reordered().is_none());
    assert_eq!(s.line_text(0).unwrap(), "two");
    let d = crate::sort_by_time(dlt("d.dlt", &[(9, "D", "d0"), (3, "D", "d1")]), &Progress::new()).unwrap();
    assert_eq!(texts(&*d), ["d1", "d0"]);
}

/// Records sorted by time answer `file_line` as their file does (11-28 R6):
/// the GUI asks `file_line(0).is_some()` whether a tab reads records.
#[test]
fn records_sorted_by_time_answer_their_file_lines() {
    use crate::input::profile::{Profile, Why};
    use crate::input::records::{RecordFile, RecordSplit};
    use crate::input::timed::Timed;
    let rec = |name: &str, text: &str| -> Box<dyn LogSource> {
        let r = RecordFile::from_bytes(name, text.as_bytes().to_vec(), RecordSplit::parse(r"start=/^\d{4}-/").unwrap());
        Box::new(Timed::text(Box::new(r), &Profile::builtin(), Why::Default, 0.0, &Progress::new()).unwrap())
    };
    let a = rec("a.log", "2026-01-01 10:00:01 [INFO] a1\n  more\n2026-01-01 10:00:03 [INFO] a2\n  more\n");
    let b = rec("b.log", "2026-01-01 10:00:02 [WARN] b1\n  more\n");
    let c = Concat::new(vec![a, b]).unwrap();
    let concat: Vec<_> = (0..c.line_count()).map(|r| c.file_line(r)).collect();
    let m = Merged::new(c, &Progress::new()).unwrap();
    let merged: Vec<_> = (0..m.line_count()).map(|r| m.file_line(r)).collect();
    println!("concat {concat:?} merged {merged:?}");
    assert_eq!(concat, [Some(0), Some(2), Some(0)]);
    assert_eq!(merged, [Some(0), Some(0), Some(2)], "a1, b1, a2");
}
