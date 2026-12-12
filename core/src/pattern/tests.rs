use super::compare::g2;
use super::*;
use crate::engine::search::{Filter, search};
use crate::input::mem::{MemSource, Row};
use crate::{Query, TextFile};

fn text(lines: &[&str]) -> TextFile {
    TextFile::from_bytes("t", lines.join("\n").into_bytes())
}

fn templates(ps: &Patterns) -> Vec<String> {
    ps.patterns.iter().map(Pattern::template).collect()
}

fn detect_all(source: &dyn LogSource) -> Patterns {
    let options = PatternOptions { lines: true, ..Default::default() };
    let ps = detect(source, None, &options, &Progress::new()).unwrap();
    check_queries(source, &ps);
    ps
}

/// Every pattern's query finds at least its own lines; kept lines
/// ([`PatternOptions::lines`]) are each in one pattern, as many as it
/// counts, and its query finds them.
fn check_queries(source: &dyn LogSource, ps: &Patterns) {
    let mut covered = 0;
    let mut seen = std::collections::HashSet::new();
    let kept = ps.patterns.iter().any(|p| !p.lines[0].is_empty() || !p.lines[1].is_empty());
    for p in &ps.patterns {
        let q = Query::compile_in(&ps.query(p), source.schema(), &Default::default()).unwrap();
        let res = search(source, &Filter::Query(q), &Progress::new()).unwrap();
        assert!(res.lines.len() as u64 >= p.count(), "{}: {} < {}", ps.query(p), res.lines.len(), p.count());
        assert!(res.contains(p.first()) && res.contains(p.last()), "{}", ps.query(p));
        covered += p.count();
        if kept {
            for side in 0..2 {
                let l = &p.lines[side];
                assert_eq!(l.len() as u64, p.sides[side].count, "{}", p.template());
                assert!(l.windows(2).all(|w| w[0] < w[1]), "{}", p.template());
                if let (Some(a), Some(b)) = (l.first(), l.last()) {
                    assert_eq!((*a, *b), (p.sides[side].first, p.sides[side].last), "{}", p.template());
                }
                for &line in l {
                    assert!(res.contains(line), "{} misses line {line}", ps.query(p));
                    assert!(seen.insert((side, line)), "line {line} in two patterns");
                }
            }
        }
    }
    assert_eq!(covered, ps.total());
    if kept {
        assert_eq!(seen.len() as u64, ps.total());
    }
}

#[test]
fn masks_values() {
    let m = |s| mask(s).replace(MASK, "<*>");
    assert_eq!(m("peer=10.0.3.7"), "peer=<*>");
    assert_eq!(m("2026-10-17"), "<*>");
    assert_eq!(m("10:00:01.123"), "<*>");
    assert_eq!(m("abc-12"), "abc-<*>");
    assert_eq!(m("id=0x1f,"), "id=<*>,");
    assert_eq!(m("12ms"), "<*>");
    assert_eq!(m("-5"), "-<*>");
    assert_eq!(m("plain"), "plain");
    assert_eq!(m("żółw7"), "<*>");
    assert_eq!(m("żółw-7"), "żółw-<*>");
}

#[test]
fn atoms_by_character_class() {
    let a = atomize("gear=D [ok] x_1 \u{E000}ms");
    let t: Vec<(Sep, &str)> = a.iter().map(|(s, t)| (*s, t.as_str())).collect();
    use Sep::*;
    assert_eq!(
        t,
        [
            (Tight, "gear"),
            (Tight, "="),
            (Tight, "D"),
            (Space, "["),
            (Tight, "ok"),
            (Tight, "]"),
            (Space, "x_1"),
            (Space, "\u{E000}"),
            (Tight, "ms")
        ]
    );
}

#[test]
fn groups_messages_by_template() {
    let f = text(&[
        "2026-10-17 10:00:00.001 [INFO] net connected peer=10.0.0.1 in 12 ms",
        "2026-10-17 10:00:00.002 [WARN] disk almost full: 91%",
        "2026-10-17 10:00:00.003 [INFO] net connected peer=10.0.0.7 in 3 ms",
        "2026-10-17 10:00:00.004 [INFO] user alice logged in",
        "2026-10-17 10:00:00.005 [INFO] user bob logged in",
        "2026-10-17 10:00:00.006 [WARN] disk almost full: 97%",
        "2026-10-17 10:00:00.007 [INFO] user carol logged in",
    ]);
    let ps = detect_all(&f);
    let t: Vec<(u64, String)> = ps.patterns.iter().map(|p| (p.count(), p.template())).collect();
    assert_eq!(
        t,
        [
            (3, "<*> <*> [INFO] user <*> logged in".to_owned()),
            (2, "<*> <*> [INFO] net connected peer=<*> in <*> ms".to_owned()),
            (2, "<*> <*> [WARN] disk almost full: <*>%".to_owned()),
        ]
    );
    assert_eq!((ps.patterns[0].first(), ps.patterns[0].last()), (3, 6));
}

#[test]
fn only_given_lines() {
    let f = text(&["a 1", "b x y", "a 2", "b x z"]);
    let ps = detect(&f, Some(&[1, 3]), &PatternOptions::default(), &Progress::new()).unwrap();
    assert_eq!(ps.lines, [2, 0]);
    assert_eq!(templates(&ps), ["b x <*>"]);
}

#[test]
fn chunks_merge_like_one() {
    // More lines than a chunk: the parts' templates are merged.
    let mut lines = Vec::new();
    for i in 0..(CHUNK * 2 + 10) {
        lines.push(match i % 3 {
            0 => format!("send {i} bytes to node{}", i % 7),
            1 => format!("recv ok from {}", ["alpha", "beta", "gamma"][i / 3 % 3]),
            _ => format!("tick {i}"),
        });
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    assert_eq!(templates(&ps), ["send <*> bytes to <*>", "recv ok from {alpha|beta|gamma}", "tick <*>"]);
    assert_eq!(ps.patterns[0].first(), 0);
    assert_eq!(ps.patterns.iter().map(Pattern::count).sum::<u64>(), lines.len() as u64);
}

#[test]
fn fields_that_tell_patterns_apart_go_into_queries() {
    let row = |text, apid| Row { text, apid: Some(apid), mcnt: None, level: None };
    let s = MemSource::new(vec![
        row("speed 10 km/h", "NAV"),
        row("speed 12 km/h", "NAV"),
        row("door open", "BODY"),
        row("door closed", "BODY"),
        // Alike, but another apid: another pattern.
        row("door open", "SEAT"),
    ]);
    let ps = detect_all(&s);
    assert_eq!(templates(&ps), ["speed <*> km/h", "door <*>", "door open"]);
    assert_eq!(ps.query(&ps.patterns[0]), r#"apid == "NAV" AND raw ~ /^\s*speed\s+[\w.:\-]+\s+km\x2fh\s*$/"#);
}

#[test]
fn states_keep_their_values() {
    let f = text(&[
        "10:00:00 NAV gear P",
        "10:00:01 OTA downloading",
        "10:00:02 NAV gear D",
        "10:00:03 OTA installing",
        "10:00:04 NAV gear D",
        "10:00:05 OTA downloading",
        "10:00:06 NAV gear N",
        "10:00:07 OTA done",
        "10:00:08 NAV gear D",
        "10:00:09 user alice logged in",
        "10:00:10 user bob logged in",
        "10:00:11 state changed from IDLE to RUN",
        "10:00:12 state changed from RUN to IDLE",
        "10:00:13 state changed from IDLE to RUN",
    ]);
    let ps = detect_all(&f);
    assert_eq!(
        templates(&ps),
        [
            "<*> NAV gear {D|P|N}",
            "<*> OTA {downloading|installing|done}",
            "<*> user <*> logged in",
            // Two places that only ever change together: two messages.
            "<*> state changed from IDLE to RUN",
            "<*> state changed from RUN to IDLE",
        ]
    );
    // Each value: its lines, where it first and last shows.
    let gear: Vec<(String, u64, LineNo, LineNo)> = ps.patterns[0]
        .slots()
        .next()
        .unwrap()
        .values
        .iter()
        .map(|v| (v.value(), v.count(), v.first(), v.last()))
        .collect();
    assert_eq!(gear, [("D".into(), 3, 2, 8), ("P".into(), 1, 0, 0), ("N".into(), 1, 6, 6)]);
    let users = ps.patterns[2].slots().next().unwrap();
    assert!(!users.is_state() && users.values.len() == 2);
}

#[test]
fn merges_what_drain_cannot() {
    let f = text(&[
        // Inside a token.
        "gear=D",
        "gear=P",
        "gear=D",
        "gear=N",
        // First.
        "RUNNING state entered",
        "IDLE state entered",
        "RUNNING state entered",
        // Of different lengths.
        "thermal throttling engaged at 91 C",
        "thermal throttling released",
        "thermal throttling engaged at 93 C",
        "thermal throttling released",
        // Not alike enough.
        "connection opened to server",
        "connection refused by peer firewall",
    ]);
    let ps = detect_all(&f);
    assert_eq!(
        templates(&ps),
        [
            "gear={D|P|N}",
            "thermal throttling {engaged at <*> C|released}",
            "{RUNNING|IDLE} state entered",
            "connection opened to server",
            "connection refused by peer firewall",
        ]
    );
    let mut off = PatternOptions::default();
    off.config.settings.merge = false;
    let ps = detect(&f, None, &off, &Progress::new()).unwrap();
    assert_eq!(ps.patterns.len(), 9);
    check_queries(&f, &ps);
}

#[test]
fn slots_that_vary_together_are_two_messages() {
    let states = ["Idle", "Active", "Done", "Idle"];
    let lines = |combos: &[(&str, &str)]| -> Vec<String> {
        let mut v = Vec::new();
        for (k, s) in states.iter().enumerate() {
            for (who, verb) in combos {
                v.push(format!("{who} the data {verb} read {k}s ago in state {s}"));
            }
        }
        v
    };
    let run = |lines: &[String]| {
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let f = text(&refs);
        let ps = detect_all(&f);
        check_queries(&f, &ps);
        templates(&ps)
    };
    // Only `Warning … was` and `status … is`: two messages.
    let mut t = run(&lines(&[("Warning", "was"), ("status", "is")]));
    t.sort();
    assert_eq!(
        t,
        [
            "Warning the data was read <*> ago in state {Idle|Active|Done}",
            "status the data is read <*> ago in state {Idle|Active|Done}",
        ]
    );
    // Every combination: the slots vary apart, one message.
    let all = [("Warning", "was"), ("status", "is"), ("Warning", "is"), ("status", "was")];
    assert_eq!(run(&lines(&all)), ["{Warning|status} the data {was|is} read <*> ago in state {Idle|Active|Done}"]);
    // A merge kept apart joins in a later pass: `status … has been`
    // (two new slots against `Warning … was`) comes before the lines
    // that show the slots apart.
    let mut v = Vec::new();
    for (who, verb, n) in
        [("Warning", "was", 4), ("status", "has been", 3), ("Warning", "has been", 2), ("status", "was", 1)]
    {
        for k in 0..n {
            v.push(format!("{who} the data {verb} read {k}s ago from the cache"));
        }
    }
    assert_eq!(run(&v), ["{Warning|status} the data {was|has been} read <*> ago from the cache"]);
}

#[test]
fn phrases_are_no_values_and_merges_dont_drift() {
    let f = text(&[
        "frame received id 5 n=1",
        "frame drawn in us 7 n=2",
        "frame received id 6 n=3",
        "frame drawn in us 8 n=4",
        "voltage mV 9 n=5",
        "voltage mV 10 n=6",
        "[INFO ] x done",
        "[ERROR] x done",
        "[INFO ] x done",
    ]);
    let ps = detect_all(&f);
    assert_eq!(
        templates(&ps),
        ["[{INFO|ERROR}] x done", "frame received id <*> n=<*>", "frame drawn in us <*> n=<*>", "voltage mV <*> n=<*>"]
    );
}

#[test]
fn values_are_no_room_for_a_phrase() {
    // Three values against a phrase are no state: `LOG: {<*> <*>
    // <*>|Probe stats LOW - MID - TOP - ns: <*> <*> <*>} Elapsed[us]` was.
    let mut v = Vec::new();
    for k in 0..6 {
        v.push(format!("LOG: {k}1 {k}2 {k}3 Elapsed[us]: {k}; #{k}"));
    }
    for k in 0..2 {
        v.push(format!("LOG: Probe stats LOW - MID - TOP - ns: {k}1 {k}2 {k}3 Elapsed[us]: {k}; #{k}"));
    }
    // Nor is a slot that exists (`red`, `green`, `blue`) room for a
    // phrase longer than a state's value (the setting `side`).
    for w in ["red", "green", "blue"] {
        v.push(format!("job {w} finished in 5 ms"));
    }
    v.push("job of the big nightly batch finished in 5 ms".into());
    let refs: Vec<&str> = v.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    check_queries(&f, &ps);
    let mut t = templates(&ps);
    t.sort();
    assert_eq!(
        t,
        [
            "LOG: <*> <*> <*> Elapsed[us]: <*>; #<*>",
            "LOG: Probe stats LOW - MID - TOP - ns: <*> <*> <*> Elapsed[us]: <*>; #<*>",
            "job <*> finished in <*> ms",
            "job of the big nightly batch finished in <*> ms",
        ]
    );
}

#[test]
fn a_shared_header_and_footer_join_nothing() {
    // Short messages between a severity tag and a counter footer: the
    // tag and footer are no sign of one message, in either stage.
    let mut v = Vec::new();
    let msgs = [
        "radar: OK",
        "Clock sync started",
        "lidar: OK",
        "Bridge state: SLEEP",
        "imu: OFFLINE",
        "Vendor ID42",
        "Clock sync done",
        "gnss: OK",
        "BatchCount: 17",
        "Bridge state: NORMAL",
        "hmi: OFFLINE",
        "Config reload requested",
    ];
    for (i, m) in msgs.iter().cycle().take(48).enumerate() {
        v.push(format!("LOG: {m} Elapsed[us]: {}; #{}", 100 + i * 37, i % 10));
    }
    let refs: Vec<&str> = v.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    let mut t = templates(&ps);
    t.sort();
    assert_eq!(
        t,
        [
            "LOG: BatchCount: <*> Elapsed[us]: <*>; #<*>",
            "LOG: Bridge state: {SLEEP|NORMAL} Elapsed[us]: <*>; #<*>",
            "LOG: Clock sync {started|done} Elapsed[us]: <*>; #<*>",
            "LOG: Config reload requested Elapsed[us]: <*>; #<*>",
            "LOG: Vendor <*> Elapsed[us]: <*>; #<*>",
            // `lone-word`: OK and OFFLINE are each the message's only
            // word (the device a value), so two patterns.
            "LOG: {imu|hmi}: OFFLINE Elapsed[us]: <*>; #<*>",
            "LOG: {radar|lidar|gnss}: OK Elapsed[us]: <*>; #<*>",
        ]
    );
    let mut config = PatternConfig::default();
    config.set("lone-word off").unwrap();
    let ps = detect(&f, None, &PatternOptions { config, ..Default::default() }, &Progress::new()).unwrap();
    assert!(
        templates(&ps).contains(&"LOG: {radar|lidar|imu|gnss|hmi}: {OK|OFFLINE} Elapsed[us]: <*>; #<*>".to_owned())
    );
}

/// A message split by the shape of a value (host names here) is one
/// pattern where one's query takes the others' lines: no line is
/// matched by another pattern's query.
#[test]
fn a_pattern_whose_lines_another_takes_joins_it() {
    let hosts = [
        "a1.cdn.example.com",
        "api.example.net",
        "x.y.z.example.org",
        "static.example.com",
        "img7.news.example.cn",
        "mail.example.de",
        "s3.eu.store.example.io",
        "w.example.com",
        "push.mobile.example.com",
        "dl.example.org",
        "t.co",
        "beacon.ads.example.net",
    ];
    let mut v = Vec::new();
    for i in 0..60 {
        v.push(format!("proxy.lab.example.edu:{} open through proxy proxy.lab.example.edu:5070 HTTPS", 5000 + i));
        v.push(format!("{}:{} open through proxy proxy.lab.example.edu:5070 HTTPS", hosts[i % 12], 400 + i));
        if i % 3 == 0 {
            v.push(format!("{}:{} open through proxy socks.lab.example.edu:1080 SOCKS5", hosts[i % 7], 80 + i));
        }
    }
    let refs: Vec<&str> = v.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    let mut owner = vec![usize::MAX; v.len()];
    for (k, p) in ps.patterns.iter().enumerate() {
        for &l in &p.lines[0] {
            owner[l as usize] = k;
        }
    }
    for (k, p) in ps.patterns.iter().enumerate() {
        let q = Query::compile_in(&ps.query(p), f.schema(), &Default::default()).unwrap();
        let res = search(&f, &Filter::Query(q), &Progress::new()).unwrap();
        let others: Vec<&str> =
            res.lines.iter().filter(|&&l| owner[l as usize] != k).map(|&l| refs[l as usize]).collect();
        assert!(others.is_empty(), "{} also takes {others:?}\n{:?}", p.template(), templates(&ps));
    }
}

/// Files opened together: the same message in each is one pattern,
/// and the file is no part of its query or of a rule made from it.
#[test]
fn the_file_is_no_context() {
    let part = |name: &str, n: usize| -> Box<dyn LogSource> {
        let lines: Vec<String> = (0..n).map(|i| format!("connected to node{i} in {} ms", 10 + i)).collect();
        Box::new(TextFile::from_bytes(name, lines.join("\n").into_bytes()))
    };
    let both = crate::input::concat::Concat::new(vec![part("a.log", 20), part("b.log", 20)]).unwrap();
    let ps = detect_all(&both);
    assert_eq!(templates(&ps), ["connected to <*> in <*> ms"]);
    assert!(ps.patterns[0].fields.is_empty(), "{:?}", ps.patterns[0].fields);
    assert!(ps.ignore_rule(&ps.patterns[0]).starts_with("*: ignore /"), "{}", ps.ignore_rule(&ps.patterns[0]));
}

#[test]
fn no_lines_no_patterns() {
    let f = text(&[]);
    let ps = detect(&f, None, &PatternOptions { lines: true, ..Default::default() }, &Progress::new()).unwrap();
    assert!(ps.patterns.is_empty());
    let ps = detect(&text(&["a 1", "b 2"]), Some(&[]), &PatternOptions::default(), &Progress::new()).unwrap();
    assert!(ps.patterns.is_empty() && ps.total() == 0);
}

#[test]
fn a_slot_that_may_be_empty() {
    let f = text(&["job done", "job done fast", "job done", "job done fast"]);
    let ps = detect_all(&f);
    assert_eq!(templates(&ps), ["job done {∅|fast}"]);
}

#[test]
fn many_values_are_no_state() {
    let names = "abcdefghijklmnopqrst";
    let lines: Vec<String> = (0..40).map(|i| format!("job {} started", &names[i % 20..i % 20 + 1])).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    assert_eq!(templates(&ps), ["job <*> started"]);
    let s = ps.patterns[0].slots().next().unwrap();
    assert!(s.overflow && s.values.len() == MAX_VALUES && !s.is_state());
}

#[test]
fn regex_specials_are_literal() {
    let f = text(&["call f(1) [ok] $5 a.b*", "call f(2) [ok] $9 a.b*", "x (a)* y", "x [b]$ y", "x (a)* y"]);
    let ps = detect_all(&f);
    assert_eq!(templates(&ps), ["x {(a)*|[b]$} y", "call f(<*>) [ok] $<*> a.b*"]);
}

/// Set A and set B: the same voltage readings and doors; B also has
/// undervoltage alarms and a panic.
fn two_sets() -> (TextFile, TextFile) {
    let mut a = Vec::new();
    for i in 0..100 {
        a.push(format!("voltage={} mV", 12000 + i));
    }
    for _ in 0..10 {
        a.push("door open".to_owned());
        a.push("door closed".to_owned());
    }
    let mut b = a.clone();
    for i in 0..9 {
        b.insert(10 * i + 5, format!("undervoltage {} mV", 9000 + i));
    }
    for _ in 0..5 {
        b.push("panic in task".to_owned());
    }
    let file = |name: &str, lines: Vec<String>| TextFile::from_bytes(name, lines.join("\n").into_bytes());
    (file("a", a), file("b", b))
}

#[test]
fn compare_ranks_new_patterns_and_values() {
    let (a, b) = two_sets();
    let (sa, sb) = (Set { source: &a, lines: None }, Set { source: &b, lines: None });
    let ps = compare(sa, sb, &PatternOptions::default(), &Progress::new()).unwrap();
    assert_eq!(ps.lines, [120, 134]);
    assert_eq!(templates(&ps), ["{voltage=|undervoltage} <*> mV", "door {open|closed}", "panic in task"]);
    // The alarm, merged into the readings' pattern, still stands out as a
    // value; the panic as a pattern; the doors don't.
    let d = differences(&ps, &Listed { min_score: 3.84, ..Default::default() });
    let what: Vec<(String, [u64; 2])> = d
        .iter()
        .map(|d| {
            let p = &ps.patterns[d.pattern];
            let name = match d.value {
                None => p.template(),
                Some((s, v)) => p.slots().nth(s).unwrap().values[v].value(),
            };
            (name, d.counts)
        })
        .collect();
    assert_eq!(
        what,
        [
            ("undervoltage".to_owned(), [0, 9]),
            ("panic in task".to_owned(), [0, 5]),
            ("voltage=".to_owned(), [100, 100])
        ]
    );
    assert_eq!(d.iter().map(|d| d.change).collect::<Vec<_>>(), [Change::New, Change::New, Change::Changed]);
    assert!(d[0].ratio() > 5.0 && d[1].ratio() > 5.0 && d[2].ratio() < 1.0);
    // Where each side's lines are: B's first alarm, A's first reading.
    let p = &ps.patterns[0];
    assert_eq!(p.slots().next().unwrap().values[1].sides[1].first, 5);
    assert_eq!((p.sides[0].first, p.sides[1].count), (0, 109));
}

#[test]
fn compare_two_filters_of_one_file() {
    let f = text(&["x 1", "y on", "x 2", "y off", "x 3", "y on", "y on", "x 4"]);
    let (a, b): (Vec<LineNo>, Vec<LineNo>) = (0..8).partition(|&l| l < 4);
    let ps = compare(
        Set { source: &f, lines: Some(&a) },
        Set { source: &f, lines: Some(&b) },
        &PatternOptions { lines: true, ..Default::default() },
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(templates(&ps), ["x <*>", "y {on|off}"]);
    // Each pattern's lines, per set.
    assert_eq!(ps.patterns[0].lines, [vec![0, 2], vec![4, 7]]);
    assert_eq!(ps.patterns[1].lines, [vec![1, 3], vec![5, 6]]);
    let y = ps.patterns[1].slots().next().unwrap();
    // `on`: line 1 in A, 5 and 6 in B; `off` only in A.
    assert_eq!(y.values[0].sides, [Tally { count: 1, first: 1, last: 1 }, Tally { count: 2, first: 5, last: 6 }]);
    assert_eq!(y.values[1].sides[1].count, 0);
    // Too few lines to be sure of a change; `off` is gone, though.
    let d = differences(&ps, &Listed { min_score: 3.84, ..Default::default() });
    assert_eq!((d.len(), d[0].change, d[0].counts), (1, Change::Gone, [1, 0]));
    // The same ones too: `x` and `y` and `on` are on both sides; most
    // lines first.
    let all = Listed { min_score: 3.84, changes: [true; 4], rows: Rows::All };
    let d = differences(&ps, &all);
    let what =
        |d: &[Difference]| -> Vec<(Change, Option<(usize, usize)>)> { d.iter().map(|d| (d.change, d.value)).collect() };
    assert_eq!(
        what(&d),
        [(Change::Gone, Some((0, 1))), (Change::Same, None), (Change::Same, None), (Change::Same, Some((0, 0)))]
    );
    assert_eq!((d[1].pattern, d[2].pattern), (0, 1), "x and y: 4 lines each, by pattern");
    // Only the same ones, patterns only; values only.
    let same = Listed { changes: Listed::parse_changes("same").unwrap(), rows: Rows::Patterns, ..all };
    assert_eq!(what(&differences(&ps, &same)), [(Change::Same, None), (Change::Same, None)]);
    let values = Listed { rows: Rows::Values, ..all };
    assert_eq!(what(&differences(&ps, &values)), [(Change::Gone, Some((0, 1))), (Change::Same, Some((0, 0)))]);
}

#[test]
fn a_lone_word_is_its_own_pattern() {
    // A daemon's own log: a level glued to the pid, then function
    // names, each a message of one word.
    let names = ["dlt_message_init()", "dlt_message_free()", "dlt_message_read()"];
    let lines: Vec<String> = (0..90)
        .map(|k| match k % 3 {
            0 => format!("[ {k}.5]~DLT~  587~DEBUG    ~The connection not found or not TCP/Serial."),
            1 => format!("[ {k}.5]~DLT~  587~INFO     ~{}", names[(k / 3) % 3]),
            _ => format!("[ {k}.5]~DLT~  587~DEBUG    ~BufferLength={k}, HeaderSize=42"),
        })
        .collect();
    let f = text(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    let ps = detect_all(&f);
    for n in names {
        let t = format!("[ <*>]~DLT~ <*>~INFO ~{n}");
        assert!(templates(&ps).contains(&t), "{t} in {:?}", templates(&ps));
    }
    // lone-word off: one pattern, the name its slot.
    let mut config = PatternConfig::default();
    config.set("lone-word off").unwrap();
    let options = PatternOptions { lines: true, config, ..Default::default() };
    let ps = detect(&f, None, &options, &Progress::new()).unwrap();
    let info: Vec<String> = templates(&ps).into_iter().filter(|t| t.contains("INFO")).collect();
    assert_eq!(info.len(), 1, "{info:?}");
    // A state stays a state: words of the message in common.
    let f = text(&(0..40).map(|k| ["INFO door open", "INFO door closed"][k % 2]).collect::<Vec<_>>());
    assert_eq!(templates(&detect_all(&f)), ["INFO door {open|closed}"]);
}

#[test]
fn listed_parses() {
    assert_eq!(Listed::parse_changes("new, Same").unwrap(), [true, false, false, true]);
    assert_eq!(Listed::parse_changes("all").unwrap(), [true; 4]);
    assert!(Listed::parse_changes("").unwrap_err().contains("nothing"));
    assert!(Listed::parse_changes("new,odd").unwrap_err().contains("'odd'"));
    assert_eq!(Listed::default().changes_text(), "new,gone,changed");
    assert_eq!(Rows::parse("Values").unwrap(), Rows::Values);
    assert!(Rows::parse("slots").is_err());
}

#[test]
fn g2_weighs_the_evidence() {
    assert!(g2(0, 10_000, 1, 10_000) < 3.84);
    assert!(g2(0, 10_000, 500, 10_000) > 100.0);
    assert!(g2(50, 1000, 50, 1000) < 1e-9);
}

#[test]
fn long_messages_end_in_the_rest() {
    let long = |w: &str| {
        (0..100).map(|i| format!("{w}{}", "abc"[i % 3..i % 3 + 1].repeat(i % 5 + 1))).collect::<Vec<_>>().join(" ")
    };
    let (a, b) = (long("x"), long("y"));
    let f = text(&[&a, &a, &b]);
    let ps = detect_all(&f);
    assert!(ps.patterns.iter().all(|p| p.template().ends_with(" …")), "{:?}", templates(&ps));
}

#[test]
fn lines_that_hardly_repeat_go_to_a_catch_all() {
    // Words without digits, all different: each line a template of its
    // own, in one group (`k`, four tokens), until the group is full.
    let word = |mut n: usize| {
        let mut w = String::new();
        for _ in 0..4 {
            w.push((b'a' + (n % 26) as u8) as char);
            n /= 26;
        }
        w
    };
    let lines: Vec<String> =
        (0..300).map(|i| format!("k {} {} {}", word(i), word(i * 7 + 1), word(i * 13 + 2))).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let f = text(&refs);
    let ps = detect_all(&f);
    let unsorted: Vec<&Pattern> = ps.patterns.iter().filter(|p| p.unsorted).collect();
    assert_eq!(unsorted.len(), 1);
    assert_eq!((unsorted[0].count(), unsorted[0].template().as_str()), (300 - MAX_GROUP as u64, "<*> <*> <*> <*>"));
    assert_eq!(ps.patterns.len(), MAX_GROUP + 1);
}

#[test]
fn cancel_stops() {
    let f = text(&["a"]);
    let p = Progress::new();
    p.cancel();
    assert!(matches!(detect(&f, None, &PatternOptions::default(), &p), Err(Error::Cancelled)));
}

// ---- The configuration's rules ----

/// The lines of `states_keep_their_values`, as a file.
fn states() -> TextFile {
    text(&[
        "10:00:00 NAV gear P",
        "10:00:01 OTA downloading",
        "10:00:02 NAV gear D",
        "10:00:03 OTA installing",
        "10:00:04 NAV gear D",
        "10:00:05 OTA downloading",
        "10:00:06 NAV gear N",
        "10:00:07 OTA done",
        "10:00:08 NAV gear D",
        "10:00:09 user alice logged in",
        "10:00:10 user bob logged in",
        "10:00:11 state changed from IDLE to RUN",
        "10:00:12 state changed from RUN to IDLE",
        "10:00:13 state changed from IDLE to RUN",
    ])
}

/// Patterns of `source` with the configuration `config` (a `patterns`
/// file's text), each line kept and the queries checked.
fn detect_with(source: &dyn LogSource, config: &str) -> Patterns {
    let config = PatternConfig::parse(config).unwrap();
    let options = PatternOptions { lines: true, config, ..Default::default() };
    let ps = detect(source, None, &options, &Progress::new()).unwrap();
    check_queries(source, &ps);
    ps
}

#[test]
fn keep_puts_a_word_in_no_slot() {
    let f = states();
    let ps = detect_with(&f, "*: keep D\n");
    let t = templates(&ps);
    assert!(t.contains(&"<*> NAV gear D".to_owned()) && t.contains(&"<*> NAV gear <*>".to_owned()), "{t:?}");
    // Stage 2 too: `gear D` from stage 1 doesn't join `gear <*>` (P and
    // N, once each: no state).
    assert!(ps.stats.rules >= 1, "{:?}", ps.stats);
}

#[test]
fn apart_keeps_values_out_of_one_slot() {
    let f = states();
    let t = templates(&detect_with(&f, "*: apart downloading done\n"));
    assert!(
        t.contains(&"<*> OTA {downloading|installing}".to_owned()) && t.contains(&"<*> OTA done".to_owned()),
        "{t:?}"
    );
    // Other slots as without the rule.
    assert!(t.contains(&"<*> NAV gear {D|P|N}".to_owned()), "{t:?}");
}

#[test]
fn max_slots_refuses_merges() {
    let f = states();
    let ps = detect_with(&f, "*: max-slots 0\n");
    assert!(ps.patterns.iter().all(|p| p.slots().count() == 0), "{:?}", templates(&ps));
    assert_eq!(ps.patterns.len(), 10, "{:?}", templates(&ps));
    assert!(ps.stats.rules >= 1);
}

#[test]
fn value_and_literal_rules_mask_text() {
    let f = states();
    let ps = detect_with(&f, "*: value /alice|bob/\n");
    let user = ps.patterns.iter().find(|p| p.template() == "<*> user <*> logged in").unwrap();
    // A masked value, not a slot; its query finds any text there.
    assert_eq!(user.slots().count(), 0);
    let f = text(&["ECU1 reset", "ECU2 reset", "ECU1 reset", "ECU1 reset", "ECU2 reset"]);
    assert_eq!(templates(&detect_with(&f, "")), ["<*> reset"]);
    assert_eq!(templates(&detect_with(&f, r"*: literal /ECU\d/")), ["{ECU1|ECU2} reset"]);
    let m = |tok, config: &str| {
        let c = PatternConfig::parse(config).unwrap();
        mask_with(tok, &c.local(&[], &[])).replace(MASK, "<*>")
    };
    assert_eq!(m("id=ECU12,v=17", r"*: literal /ECU\d+/"), "id=ECU12,v=<*>");
    assert_eq!(m("to=db.example.com:5432", r"*: value /[a-z]+(\.[a-z]+)+/"), "to=<*>:<*>");
    assert_eq!(m("peer=10.0.0.1", r"*: value /zzz/"), "peer=<*>");
}

#[test]
fn a_patterns_ignore_rule_leaves_it_out() {
    let row = |text, apid| Row { text, apid: Some(apid), mcnt: None, level: None };
    let s = MemSource::new(vec![
        row("speed 10 km/h", "NAV"),
        row("speed 12 km/h", "NAV"),
        row("door \"a/b\" open", "BODY"),
        row("door \"a/b\" closed", "BODY"),
        row("speed 11 km/h", "SEAT"),
    ]);
    let ps = detect_all(&s);
    assert_eq!(templates(&ps), ["speed <*> km/h", "door \"a/b\" <*>", "speed <*> km/h"]);
    let rule = ps.ignore_rule(&ps.patterns[0]);
    assert_eq!(rule, r#"apid == "NAV": ignore /^\s*speed\s+[\w.:\-]+\s+km\/h\s*$/"#);
    let t = templates(&detect_with(&s, &rule));
    assert_eq!(t, ["door \"a/b\" <*>", "speed <*> km/h"]);
    let t = templates(&detect_with(&s, &ps.ignore_rule(&ps.patterns[1])));
    assert_eq!(t, ["speed <*> km/h", "speed <*> km/h"]);
}

#[test]
fn a_pattern_as_a_library_query_captures_its_states() {
    let f = states();
    let ps = detect_with(&f, "");
    let gear = ps.patterns.iter().find(|p| p.template() == "<*> NAV gear {D|P|N}").unwrap();
    let q = ps.library_query(gear);
    assert_eq!((q.name.as_str(), q.states.as_slice()), ("nav_gear", &["gear".to_owned()][..]));
    assert_eq!(q.nfd, r"raw ~ /^\s*[\w.:\-]+\s+NAV\s+gear\s+(?<gear>(?:D|P|N))\s*$/");
    // Its signal: the gear on each line.
    let mut signals = crate::Signals::default();
    signals.set(crate::SignalDef::parse_spec(&format!("gear(gear):enum={}", q.nfd)).unwrap());
    let query = Query::compile_in("@gear == N", f.schema(), &signals).unwrap();
    let res = search(&f, &Filter::Query(query), &Progress::new()).unwrap();
    assert!(res.lines.contains(&6), "{:?}", res.lines);
    // No state: no group; the name from the first words.
    let user = ps.patterns.iter().find(|p| p.template() == "<*> user <*> logged in").unwrap();
    let q = ps.library_query(user);
    assert_eq!((q.name.as_str(), q.states.len()), ("user_logged_in", 0));
    assert_eq!(q.nfd, ps.query(user));
}

/// A context with a few lines in each chunk (too few to tell its
/// header alone) is sampled on all its chunks' lines together.
#[test]
fn rare_contexts_are_sampled_across_chunks() {
    let msgs =
        ["LOG: pump on Elapsed[us]: 5; #1", "LOG: fan Elapsed[us]: 7; #2", "LOG: door open now Elapsed[us]: 9; #3"];
    let config = PatternConfig::default();
    let tasks: Vec<(usize, usize, usize)> = (0..4).map(|c| (0, c * 100, c * 100 + 100)).collect();
    let mut parts: Vec<Chunk> = (0..4).map(|_| (Drain::new(0, MAX_PER_CHUNK), Vec::new(), 0)).collect();
    let rests: Vec<Rest> = tasks
        .iter()
        .map(|&(_, from, _)| {
            let mut s = Sample::default();
            for (k, m) in msgs.iter().enumerate() {
                let toks: Vec<Cow<str>> = m.split_ascii_whitespace().map(mask).collect();
                s.count(&toks, 3);
                s.held.push((from + k, (from + k) as LineNo, toks.iter().map(|t| t.to_string()).collect(), vec![]));
            }
            vec![(7, s)]
        })
        .collect();
    // Three lines a chunk: no header there.
    assert!(rests[0][0].1.boilerplate(&config.local(&[], &[])).is_empty());
    let (d, lines) = pool(&mut parts, rests, &tasks, &config, &[], 0, true).expect("pooled");
    let mut boiler = d.boiler[&7].clone();
    boiler.sort();
    assert_eq!(boiler, ["Elapsed[us]:".into(), "LOG:".into()] as [Box<str>; 2]);
    assert_eq!(lines.len(), 12);
    assert_eq!(lines[3], (1, 0, lines[0].2), "chunk 1's first line: the same message as chunk 0's");
    assert!(parts.iter().all(|(d, _, _)| d.clusters.is_empty()));
}

#[test]
fn explain_says_why_apart() {
    let f = states();
    let ps = detect_with(&f, "");
    let find = |ps: &Patterns, t: &str| ps.patterns.iter().find(|p| p.template() == t).cloned().unwrap();
    let (a, b) = (find(&ps, "<*> state changed from IDLE to RUN"), find(&ps, "<*> state changed from RUN to IDLE"));
    let why = explain(&a, &b, &PatternConfig::default());
    assert!(why.last().unwrap().contains("2 new slots at once, more than new-slots 1"), "{why:?}");
    assert_eq!(why[0], "they differ: “IDLE to” / “∅” (2 and 0 tokens, a new slot)");
    let config = PatternConfig::parse("new-slots 2\n").unwrap();
    assert!(explain(&a, &b, &config).last().unwrap().starts_with("one pattern"));
    // A rule.
    let kept = detect_with(&f, "*: keep D\n");
    let (d, pn) = (find(&kept, "<*> NAV gear D"), find(&kept, "<*> NAV gear <*>"));
    let config = PatternConfig::parse("*: keep D\n").unwrap();
    let why = explain(&d, &pn, &config);
    assert!(why.iter().any(|w| w == "rule keep D: the word would be in a slot"), "{why:?}");
    assert_eq!(why.last().unwrap(), "apart: a rule refuses");
    // Fields.
    let row = |text, apid| Row { text, apid: Some(apid), mcnt: None, level: None };
    let s = MemSource::new(vec![row("door open", "BODY"), row("door open", "SEAT")]);
    let ps = detect_with(&s, "");
    let why = explain(&ps.patterns[0], &ps.patterns[1], &PatternConfig::default());
    assert_eq!(why, ["apart: their apid differs (BODY / SEAT); patterns never join across fields"]);
}

#[test]
fn ignore_leaves_lines_out() {
    let f = states();
    let ps = detect_with(&f, "*: ignore /OTA/\n");
    assert!(templates(&ps).iter().all(|t| !t.contains("OTA")));
    assert_eq!((ps.lines[0], ps.stats.ignored[0]), (10, 4));
    let ps = detect_with(&f, "*: ignore\n");
    assert!(ps.patterns.is_empty() && ps.lines[0] == 0);
}

#[test]
fn no_merge_and_settings() {
    let f = states();
    let off = templates(&detect_with(&f, "merge off\n"));
    assert_eq!(templates(&detect_with(&f, "*: no-merge\n")), off);
    // Two words may become wildcards at once: `state changed from …`
    // joins in stage 1.
    let t = templates(&detect_with(&f, "new-wildcards 2\nmerge off\n"));
    assert!(t.contains(&"<*> state changed from {IDLE|RUN} to {RUN|IDLE}".to_owned()), "{t:?}");
    // And in stage 2, two new slots at once.
    let t = templates(&detect_with(&f, "new-slots 2\n"));
    assert_eq!(t.iter().filter(|t| t.contains("state changed")).count(), 1, "{t:?}");
    // Gear's three values: no state with two at most.
    let ps = detect_with(&f, "state-values 2\n");
    let gear = ps.patterns.iter().find(|p| p.template().contains("gear")).unwrap();
    assert_eq!(gear.template(), "<*> NAV gear <*>");
    assert!(gear.slots().next().unwrap().overflow);
}

#[test]
fn rules_apply_to_their_scope() {
    let row = |text, apid| Row { text, apid: Some(apid), mcnt: None, level: None };
    let mut rows = Vec::new();
    for apid in ["NAV", "BODY"] {
        for v in ["D", "P", "D", "N"] {
            rows.push(row(format!("gear {v}").leak(), apid));
        }
    }
    let s = MemSource::new(rows);
    let t = templates(&detect_with(&s, "apid == NAV: keep D\n"));
    assert_eq!(t, ["gear {D|P|N}", "gear D", "gear <*>"], "{t:?}");
    let t = templates(&detect_with(&s, "apid == B*: max-slots 0\n"));
    assert_eq!(t, ["gear {D|P|N}", "gear D", "gear P", "gear N"], "{t:?}");
}

#[test]
fn header_words_are_passed_over() {
    let c = PatternConfig::parse("*: header LOG:\n").unwrap();
    let local = c.local(&[], &[]);
    let mut d = Drain::new(0, MAX_PER_CHUNK);
    let mut s = Sample::default();
    let toks: Vec<Cow<str>> = ["LOG:", "x"].map(Cow::Borrowed).to_vec();
    s.count(&toks, 3);
    s.held.push((0, 0, vec!["LOG:".into(), "x".into()], vec![]));
    flush(&mut d, 7, &s, &local, 0, 0, &mut []);
    assert_eq!(d.boiler[&7], vec![Box::from("LOG:")]);
}

/// UART-style lines: a time and a source before each message
/// (`[00:00:01.234] [uart2:MODEM] battery 37%`), `n` of them.
fn uart(n: usize) -> TextFile {
    let msgs = ["wifi connected rssi=-{}", "battery {}%", "task idle", "sensor read failed", "boot complete"];
    let srcs = ["MCU", "APP", "MODEM"];
    let mut x: u64 = 7;
    let mut next = |m: u64| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) % m
    };
    let lines: Vec<String> = (0..n)
        .map(|i| {
            let msg = msgs[next(5) as usize].replace("{}", &(next(90) + 1).to_string());
            let (uart, src) = (next(4), srcs[next(3) as usize]);
            format!("[00:{:02}:{:02}.{:03}] [uart{uart}:{src}] {msg}", i / 600 % 60, i / 10 % 60, next(1000))
        })
        .collect();
    TextFile::from_bytes("uart.log", lines.join("\n").into_bytes())
}

/// Each pattern's query finds exactly its lines.
fn queries_exact(source: &dyn LogSource, ps: &Patterns) {
    for p in &ps.patterns {
        let q = Query::compile_in(&ps.query(p), source.schema(), &Default::default()).unwrap();
        let res = search(source, &Filter::Query(q), &Progress::new()).unwrap();
        assert_eq!(res.lines.len() as u64, p.count(), "{}", ps.query(p));
    }
}

/// A slot stage 2 made from two templates of different shapes
/// (`[INFO ]` is two tokens, `[DEBUG]` one) is read from the lines: its
/// values are each line's, counted per set exactly, and the queries
/// still find every line. (LogHub OpenStack's request lines, before:
/// one chunk's template cut them otherwise than the next's, and a value
/// "changed" at line 65 536.)
#[test]
fn values_stage_2_made_are_read_from_the_lines() {
    let names = ["alice", "bob", "carol"];
    let line = |k: usize| {
        let level = ["[INFO ]", "[DEBUG]", "[WARN ]"][k % 3];
        format!("2026-01-01 00:00:{:02} {level} svc session opened user={}", k % 60, names[(k / 3) % 3])
    };
    let text = |range: std::ops::Range<usize>| {
        TextFile::from_bytes(
            "t",
            range
                .map(line)
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
                .into_bytes(),
        )
    };
    let (a, b) = (text(0..300), text(300..390));
    let ps = compare(
        Set { source: &a, lines: None },
        Set { source: &b, lines: None },
        &Default::default(),
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(ps.patterns.len(), 1, "{:?}", templates(&ps));
    let p = &ps.patterns[0];
    let values: Vec<(String, [u64; 2])> =
        p.slots().flat_map(|s| &s.values).map(|v| (v.value(), [v.sides[0].count, v.sides[1].count])).collect();
    for want in ["INFO", "DEBUG", "WARN"] {
        assert!(values.contains(&(want.to_owned(), [100, 30])), "{want}: {values:?}");
    }
    for (n, want) in names.iter().enumerate() {
        let count = |r: std::ops::Range<usize>| r.filter(|k| (k / 3) % 3 == n).count() as u64;
        assert!(values.contains(&((*want).to_owned(), [count(0..300), count(300..390)])), "{want}: {values:?}");
    }
    assert!(p.slots().all(|s| !s.unread()));
    check_queries(&a, &detect_all(&a));
}

/// DLT non-verbose messages no FIBEX describes (`[1001] 0a ff 3c …`)
/// group by their message id (`mid`, a field naming the message), and
/// their bytes are one value whatever their count: one pattern per
/// message, its query finding its lines. Before, the id was masked and
/// each byte a word: thousands of templates, most *not sorted*.
#[test]
fn non_verbose_messages_group_by_their_id() {
    use crate::input::dlt::writer::{Msg, Payload};
    let mut bytes = Vec::new();
    for k in 0..300u32 {
        let id = 1001 + k % 3;
        let data: Vec<u8> = (0..(4 + k % 5)).map(|i| (0xa0 + (k * 7 + i) % 0x5f) as u8).collect();
        let mut m = Msg::log(crate::Level::Info, "ECU1", "X", "Y", vec![]);
        m.ext = None;
        m.secs += k;
        m.payload = Payload::NonVerbose { id, data };
        m.encode(&mut bytes);
    }
    let d = crate::DltFile::from_bytes("nv.dlt", bytes);
    let ps = detect_all(&d);
    assert_eq!(ps.patterns.len(), 3, "{:?}", templates(&ps));
    for p in &ps.patterns {
        assert_eq!(p.count(), 100);
        assert!(p.fields.iter().any(|(n, v)| n == "mid" && v.starts_with("100")), "{:?}", p.fields);
        assert_eq!(p.template(), "[<*>] <*>");
    }
    // Numbers in a row are numbers, each a value: no letter, no bytes.
    let t = text(&["took 12 34 56 ms", "took 12 34 57 ms"]);
    assert_eq!(templates(&detect_all(&t)), ["took <*> <*> <*> ms"]);
}

/// A file's kind: its profile (text), its protocol (DLT); a view of two
/// kinds has none.
#[test]
fn a_files_kind_is_its_profile_or_protocol() {
    use crate::input::dlt::writer::{Arg, Msg, Value};
    use crate::input::profile::{Profile, Why};
    let read = |lines: &[&str]| {
        crate::input::timed::Timed::text(
            Box::new(text(lines)),
            &Profile::builtin(),
            Why::Default,
            0.0,
            &Progress::new(),
        )
        .unwrap()
    };
    let t = read(&["2026-01-01 00:00:01 a", "2026-01-01 00:00:02 b"]);
    assert_eq!(kind_scope(&t), [("profile".to_owned(), "default".to_owned())]);
    assert!(kind_scope(&text(&["a"])).is_empty(), "no profile field: no kind");
    let mut bytes = Vec::new();
    for (i, apid) in ["NAV", "PWR"].iter().enumerate() {
        let mut m = Msg::log(crate::Level::Info, "ECU1", apid, "CTX", vec![Arg::from(Value::Str("x".into()))]);
        m.secs += i as u32;
        m.encode(&mut bytes);
    }
    let d = crate::DltFile::from_bytes("t.dlt", bytes);
    assert_eq!(kind_scope(&d), [("proto".to_owned(), "DLT".to_owned())]);
    let both = crate::input::concat::Concat::new(vec![Box::new(t), Box::new(d)]).unwrap();
    assert!(kind_scope(&both).is_empty(), "{:?}", kind_scope(&both));
}

/// A text log in a view with a DLT (every text line was in one
/// empty pattern): a text line's `payload` is its own line (R6), so it
/// is grouped as alone, without the view's columns, and its queries
/// match `payload` as the DLT's do.
#[test]
fn a_text_log_beside_a_dlt_is_grouped_by_its_lines() {
    use crate::input::dlt::writer::{Arg, Msg, Value};
    use crate::input::profile::{Profile, Why};
    let lines: Vec<String> = (0..30)
        .map(|i| match i % 3 {
            0 => format!("2026-01-01 00:00:{i:02} INFO http GET /api/item/{i} took {} ms", i * 7),
            1 => format!("2026-01-01 00:00:{i:02} WARN cache miss for key user{i}"),
            _ => format!("2026-01-01 00:00:{i:02} ERROR db reset after {} retries", i % 5),
        })
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let t = crate::input::timed::Timed::text(
        Box::new(text(&refs)),
        &Profile::builtin(),
        Why::Default,
        0.0,
        &Progress::new(),
    )
    .unwrap();
    let mut bytes = Vec::new();
    for i in 0..20u32 {
        let s = if i % 2 == 0 { format!("speed {i} km/h") } else { format!("gps fix lost, {i} satellites") };
        let mut m = Msg::log(crate::Level::Info, "ECU1", "NAV", "CTX", vec![Arg::from(Value::Str(s))]);
        m.secs += i;
        m.encode(&mut bytes);
    }
    let d = crate::DltFile::from_bytes("t.dlt", bytes);
    let both = crate::input::concat::Concat::new(vec![Box::new(t), Box::new(d)]).unwrap();
    let ps = detect_all(&both);
    assert_eq!(ps.field.as_deref(), Some("payload"));
    let mut found = templates(&ps);
    found.sort();
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found.iter().any(|t| t == "<*> <*> WARN cache miss for key <*>"), "as alone: {found:?}");
    assert!(found.iter().any(|t| t.contains("ERROR db reset after <*> retries")), "{found:?}");
    assert!(found.contains(&"speed <*> km/h".to_owned()), "{found:?}");
    for p in &ps.patterns {
        assert!(!p.whole_line && ps.query(p).contains("payload ~ /"), "{}", ps.query(p));
    }
}

/// A value not known (text around a stage-1 slot, its lines not read)
/// is no value: shown as such, never a state's, never compared.
#[test]
fn a_value_not_known_is_not_compared() {
    let value = |text: &str, a: u64, b: u64| SlotValue {
        text: text.into(),
        sides: [Tally { count: a, first: 0, last: 0 }, Tally { count: b, first: 1, last: 1 }],
    };
    let slot = Slot { values: vec![value("osapi", 10, 5), value(&format!("{ANY} {ANY}"), 7, 0)], ..Default::default() };
    assert!(slot.unread() && !slot.is_state());
    assert_eq!(slot.values[1].value(), NOT_READ);
    let p = Pattern {
        parts: vec![
            Part { sep: Sep::Space, atom: Atom::Lit("svc".into()) },
            Part { sep: Sep::Space, atom: Atom::Slot(slot) },
        ],
        sides: [Tally { count: 17, first: 0, last: 0 }, Tally { count: 5, first: 1, last: 1 }],
        unsorted: false,
        fields: vec![],
        lines: Default::default(),
        ids: vec![],
        loose: false,
        prefix: None,
        whole_line: false,
    };
    let ps = Patterns { field: None, patterns: vec![p], lines: [17, 5], stats: Default::default() };
    let all = Listed { min_score: 0.0, changes: [true; 4], rows: Rows::All };
    assert!(differences(&ps, &all).iter().all(|d| d.value.is_none()), "no value rows");
}

/// `prefix`: the time and source before each message aren't the
/// message, so short messages stay apart and a source isn't a state;
/// named groups are fields that keep lines apart, and the queries find
/// the lines with their prefix (owner, 2026-11-26).
#[test]
fn a_prefix_is_not_the_message() {
    let f = uart(3000);
    // Without the rule the prefix is most of a short line.
    let t = templates(&detect_all(&f));
    assert!(t.iter().any(|t| t.contains("{MCU|") || t.contains("{APP|") || t.contains("{MODEM|")), "{t:?}");
    // Cut, no groups: the five messages, nothing else.
    let ps = detect_with(&f, r"*: prefix /\[[^\]]*\] \[[^\]]*\] /");
    let mut t = templates(&ps);
    t.sort();
    assert_eq!(
        t,
        ["battery <*>%", "boot complete", "sensor read failed", "task idle", "wifi connected rssi=-<*>"],
        "{t:?}"
    );
    assert!(ps.patterns.iter().all(|p| p.fields.is_empty()));
    assert!(ps.query(&ps.patterns[0]).starts_with(r"raw ~ /^(?:\[[^\]]*\] \[[^\]]*\] )\s*"));
    queries_exact(&f, &ps);
    // A named group is a field: the messages per source, each query
    // pinned to its source in the regex (no field `src` in NFD).
    let ps = detect_with(&f, r"*: prefix /\[[^\]]*\] \[uart\d:(?<src>\w+)\] /");
    assert_eq!(ps.patterns.len(), 15, "{:?}", templates(&ps));
    let boot = ps.patterns.iter().find(|p| p.template() == "boot complete").unwrap();
    let src = &boot.fields[0];
    assert_eq!(src.0, "src");
    let q = ps.query(boot);
    assert!(q.starts_with(&format!(r"raw ~ /^(?:\[[^\]]*\] \[uart\d:(?:{})\] )", src.1)), "{q}");
    queries_exact(&f, &ps);
    // An ignore rule may be scoped by a group, and sees the message.
    let ps = detect_with(&f, "*: prefix /\\[[^\\]]*\\] \\[uart\\d:(?<src>\\w+)\\] /\nsrc == MCU: ignore /^task/\n");
    assert_eq!(ps.patterns.len(), 14, "{:?}", templates(&ps));
}

/// A prefix rule scoped to some lines: the others are the message as
/// they are, and a cut line never shares a pattern with an uncut one.
#[test]
fn a_prefix_cuts_only_where_it_matches() {
    let f = text(&[
        "[a] boot complete",
        "[b] boot complete",
        "boot complete",
        "boot complete",
        "[c] task idle",
        "task idle",
        "x [d] task idle",
    ]);
    let ps = detect_with(&f, r"*: prefix /\[\w\] /");
    let counts: Vec<(String, u64)> = ps.patterns.iter().map(|p| (p.template(), p.count())).collect();
    assert!(counts.contains(&("boot complete".into(), 2)), "{counts:?}");
    assert_eq!(counts.iter().filter(|(t, _)| t == "boot complete").count(), 2, "{counts:?}");
    // Cut (0, 1, 4) and uncut lines never in one pattern.
    let cut = [0, 1, 4];
    for p in &ps.patterns {
        let l = &p.lines[0];
        assert!(l.iter().all(|x| cut.contains(x)) || l.iter().all(|x| !cut.contains(x)), "{}: {l:?}", p.template());
    }
}

#[test]
fn pin_writes_a_groups_value_in() {
    let v = |n: &str| (n == "uart").then(|| "uart0".to_owned());
    assert_eq!(pin(r"^(?:\[(?<uart>\w+)\] )", &v), r"^(?:\[(?:uart0)\] )");
    assert_eq!(pin(r"^(?:(?P<uart>\w+(x|y)) (?<src>\w+))", &v), r"^(?:(?:uart0) (?:\w+))");
    // Escapes, classes with brackets and parentheses, values escaped.
    assert_eq!(pin(r"^(?:\((?<k>[]()]+)\))", &|_| Some("a.b".into())), r"^(?:\((?:a\.b)\))");
    assert_eq!(pin(r"^(?:[\]](?<uart>[^)]))", &v), r"^(?:[\]](?:uart0))");
}
