//! Filtering: produce the set of matching lines (klogg's "filtered view").
//!
//! Fast path — sources with a contiguous buffer and a filter that has a
//! *prefilter regex* (every plain regex search; DSL queries containing a
//! positive `raw ~ /…/` in a top-level AND): the buffer is split into
//! line-aligned chunks searched in parallel. Inside a chunk the regex runs
//! over raw bytes; on a hit the candidate line is verified (full query, or a
//! cross-line check for plain regexes) and the scan skips to the next line.
//! Lines without hits cost only the SIMD-accelerated regex scan.
//!
//! Slow path — everything else (inverted regex, `level >= ERROR` alone,
//! decoded formats): every line is tested individually, still in parallel.
//! Lines are evaluated as lazy [`Event`]s, so conditions on source-supplied
//! fields (`apid == "NAV"`) never fetch or render the line text.

use crate::dsl::{DslError, Query};
use crate::event::{Event, FieldDef};
use crate::{LineNo, LogSource, Progress, Result};
use rayon::prelude::*;
use regex::bytes::{Regex, RegexBuilder};
use std::ops::Range;

const CHUNK_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const LINES_PER_TASK: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatcherOptions {
    pub case_insensitive: bool,
    /// Treat the pattern as a literal string, not a regex.
    pub fixed_string: bool,
    /// Select lines that do NOT match.
    pub invert: bool,
}

/// Plain regex filter (the klogg-style search box).
#[derive(Debug, Clone)]
pub struct Matcher {
    regex: Regex,
    options: MatcherOptions,
}

impl Matcher {
    pub fn new(pattern: &str, options: MatcherOptions) -> Result<Self> {
        let pat = if options.fixed_string { regex::escape(pattern) } else { pattern.to_owned() };
        let regex = RegexBuilder::new(&pat)
            .case_insensitive(options.case_insensitive)
            // `^`/`$` anchor at line boundaries (LF or CRLF) when we scan a
            // whole buffer, exactly as when we test a single line.
            .multi_line(true)
            .crlf(true)
            .build()?;
        Ok(Self { regex, options })
    }

    /// A plain search for a compiled regex (an NFD `raw ~ /…/`).
    pub(crate) fn from_regex(regex: Regex) -> Self {
        Self { regex, options: MatcherOptions::default() }
    }

    pub fn options(&self) -> &MatcherOptions {
        &self.options
    }

    pub fn is_line_match(&self, line: &[u8]) -> bool {
        self.regex.is_match(line) != self.options.invert
    }
}

/// The NFD query that matches the same lines as a plain text / regex
/// search with `options`, so typed text can be combined with queries:
/// `"text"` for a literal, `/regex/` (with `i` for ignore case), wrapped in
/// `NOT (…)` when inverted.
pub fn text_to_nfd(pattern: &str, options: &MatcherOptions) -> String {
    let q = if options.fixed_string && !options.case_insensitive {
        let mut s = String::from('"');
        for c in pattern.chars() {
            if c == '"' || c == '\\' {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s
    } else {
        let re = if options.fixed_string { regex::escape(pattern) } else { pattern.to_owned() };
        // `/` would end the NFD regex; a final `\` would escape that end.
        let mut body = re.replace('/', r"\x2f");
        if body.ends_with('\\') {
            body.push_str("(?:)");
        }
        format!("/{body}/{}", if options.case_insensitive { "i" } else { "" })
    };
    if options.invert { format!("NOT {q}") } else { q }
}

/// Anything the engine can filter by.
#[derive(Debug, Clone)]
pub enum Filter {
    Regex(Matcher),
    Query(Query),
}

impl Filter {
    pub fn matches(&self, ev: &mut Event<'_>) -> bool {
        match self {
            Filter::Regex(m) => m.is_line_match(ev.raw()),
            Filter::Query(q) => q.matches_event(ev),
        }
    }

    /// The filter as NFD: a query's own text, a regex filter's as
    /// [`text_to_nfd`] writes it.
    pub fn nfd(&self) -> String {
        match self {
            Filter::Regex(m) => text_to_nfd(m.regex.as_str(), &MatcherOptions { fixed_string: false, ..m.options }),
            Filter::Query(q) => q.source().to_owned(),
        }
    }

    /// Resolve query field names against a source's schema (see
    /// [`Query::bind`]). Plain regex filters need no binding.
    pub fn bind(&self, schema: &[FieldDef]) -> std::result::Result<Filter, DslError> {
        Ok(match self {
            Filter::Regex(m) => Filter::Regex(m.clone()),
            Filter::Query(q) => Filter::Query(q.clone().bind(schema)?),
        })
    }

    /// Collect the events of the signals a bound query uses in `source`
    /// (see [`Query::prepare`]).
    pub fn prepare(self, source: &dyn LogSource, progress: &Progress) -> Result<Filter> {
        Ok(match self {
            Filter::Query(q) => Filter::Query(q.prepare(source, progress)?),
            f => f,
        })
    }

    /// Give a query's `bookmark` conditions the tab's bookmarks (see
    /// [`Query::with_bookmarks`]).
    pub fn with_bookmarks(self, marks: &std::sync::Arc<crate::Bookmarks>) -> Filter {
        match self {
            Filter::Query(q) => Filter::Query(q.with_bookmarks(marks)),
            f => f,
        }
    }

    /// Whether the result depends on the bookmarks (see
    /// [`Query::uses_bookmarks`]).
    pub fn uses_bookmarks(&self) -> bool {
        matches!(self, Filter::Query(q) if q.uses_bookmarks())
    }

    /// Whether the result depends on row numbers beyond the line itself:
    /// signals (states held from earlier rows) or bookmarks. Such a filter
    /// can't run on the lines of a [reordered](LogSource::reordered)
    /// source's inner one.
    pub fn uses_rows(&self) -> bool {
        matches!(self, Filter::Query(q) if q.uses_bookmarks()
            || !q.signal_names().is_empty()
            || q.uses_windows()
            || q.uses_firsts())
    }

    /// Progress units [`Self::prepare`] has to do.
    pub(crate) fn prepare_work(&self, source: &dyn LogSource) -> u64 {
        match self {
            Filter::Query(q) => q.prepare_work(source),
            Filter::Regex(_) => 0,
        }
    }

    fn prefilter(&self) -> Option<&Regex> {
        match self {
            Filter::Regex(m) if !m.options.invert => Some(&m.regex),
            Filter::Regex(_) => None,
            Filter::Query(q) => q.prefilter(),
        }
    }

    /// Merged, sorted, non-overlapping byte ranges to highlight in a line.
    pub fn highlighter(&self) -> Highlighter {
        match self {
            Filter::Regex(m) if !m.options.invert => Highlighter { regexes: vec![m.regex.clone()] },
            Filter::Regex(_) => Highlighter::default(),
            Filter::Query(q) => Highlighter { regexes: q.highlight_regexes() },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Highlighter {
    regexes: Vec<Regex>,
}

impl Highlighter {
    pub fn spans(&self, line: &[u8]) -> Vec<Range<usize>> {
        let mut v: Vec<Range<usize>> = self
            .regexes
            .iter()
            .flat_map(|re| re.find_iter(line).filter(|m| !m.is_empty()).map(|m| m.range()))
            .collect();
        v.sort_by_key(|r| r.start);
        let mut out: Vec<Range<usize>> = Vec::with_capacity(v.len());
        for r in v {
            match out.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => out.push(r),
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchResult {
    /// Matching line numbers, ascending.
    pub lines: Vec<LineNo>,
}

impl SearchResult {
    /// Index into `lines` of the first match at or after `line`.
    pub fn position_at_or_after(&self, line: LineNo) -> usize {
        self.lines.partition_point(|&l| l < line)
    }

    pub fn contains(&self, line: LineNo) -> bool {
        self.lines.binary_search(&line).is_ok()
    }
}

pub fn search(source: &dyn LogSource, filter: &Filter, progress: &Progress) -> Result<SearchResult> {
    let filter = filter.bind(source.schema())?;
    progress.set_total(work(source, &filter) + filter.prepare_work(source));
    let filter = &filter.prepare(source, progress)?;
    Ok(SearchResult { lines: scan(source, filter, progress)? })
}

/// The parts of a source made of several that `filter` can run on one by
/// one: not when it uses bookmarks, which are the view's rows (a part's
/// own line numbers would find another file's bookmarks; review
/// 2026-11-28), nor `first(…)`, whose lines are the view's rows too.
/// Signals map a part's lines to the view themselves.
fn parts_of<'a>(source: &'a dyn LogSource, filter: &Filter) -> Option<Vec<crate::input::Part<'a>>> {
    let by_rows = matches!(filter, Filter::Query(q) if q.uses_firsts());
    source.parts().filter(|_| !filter.uses_bookmarks() && !by_rows)
}

/// Can `filter` (bound) take the buffer-scan fast path on `source` (on
/// every part, for a source made of several)?
pub(crate) fn has_fast_path(source: &dyn LogSource, filter: &Filter) -> bool {
    if let Some(r) = source.reordered().filter(|_| !filter.uses_rows()) {
        return has_fast_path(r.inner, filter);
    }
    if let Some(parts) = parts_of(source, filter) {
        return parts.iter().all(|p| has_fast_path(p.source.as_ref(), filter));
    }
    source.contiguous().is_some() && filter.prefilter().is_some()
}

/// Progress units [`scan`] reports: bytes on the fast path, else lines.
pub(crate) fn work(source: &dyn LogSource, filter: &Filter) -> u64 {
    if let Some(r) = source.reordered().filter(|_| !filter.uses_rows()) {
        return work(r.inner, filter);
    }
    if let Some(parts) = parts_of(source, filter) {
        return parts.iter().map(|p| work(p.source.as_ref(), filter)).sum();
    }
    match source.contiguous() {
        Some(buf) if filter.prefilter().is_some() => buf.len() as u64,
        _ => source.line_count(),
    }
}

/// All lines matching a bound filter. Adds to `progress` but leaves its
/// total to the caller.
pub(crate) fn scan(source: &dyn LogSource, filter: &Filter, progress: &Progress) -> Result<Vec<LineNo>> {
    // Lines of another source in another order: scan that one, map back.
    if let Some(r) = source.reordered().filter(|_| !filter.uses_rows()) {
        let mut rows: Vec<LineNo> =
            scan(r.inner, filter, progress)?.into_iter().map(|l| r.row_of[l as usize]).collect();
        rows.sort_unstable();
        return Ok(rows);
    }
    // Several sources in one: each part on its own path, lines shifted.
    if let Some(parts) = parts_of(source, filter) {
        let mut out = Vec::new();
        for p in parts {
            out.extend(scan(p.source.as_ref(), filter, progress)?.into_iter().map(|l| l + p.first));
        }
        return Ok(out);
    }
    match (source.contiguous(), filter.prefilter()) {
        (Some(buf), Some(pre)) => {
            // A plain regex only needs re-checking for hits that reach past
            // the line content; a query is always fully evaluated.
            let always_verify = matches!(filter, Filter::Query(_));
            scan_buffer(source, buf, pre, always_verify, &|l| filter.matches(l), progress)
        }
        _ => scan_lines(source, &|l| filter.matches(l), progress),
    }
}

fn scan_buffer(
    source: &dyn LogSource,
    buf: &[u8],
    pre: &Regex,
    always_verify: bool,
    verify: &(dyn Fn(&mut Event<'_>) -> bool + Sync),
    progress: &Progress,
) -> Result<Vec<LineNo>> {
    let total_lines = source.line_count();

    let mut chunks: Vec<Range<LineNo>> = Vec::new();
    let mut first = 0;
    while first < total_lines {
        let target = source.line_start(first) + CHUNK_BYTES;
        let last =
            if target >= buf.len() as u64 { total_lines } else { (source.line_of_offset(target) + 1).min(total_lines) };
        chunks.push(first..last);
        first = last;
    }

    let parts: Vec<Vec<LineNo>> = chunks
        .into_par_iter()
        .map(|lines| {
            if progress.is_cancelled() {
                return Err(crate::Error::Cancelled);
            }
            let start = source.line_start(lines.start) as usize;
            let end = source.line_start(lines.end) as usize;
            // Haystack ends at the chunk end but starts at 0 so `^` and
            // word boundaries see the real left context.
            let hay = &buf[..end];
            let mut out = Vec::new();
            let mut pos = start;
            while pos < end {
                let Some(m) = pre.find_at(hay, pos) else { break };
                // An empty match at the haystack's end (`^$`, `x*`) belongs
                // to the next chunk's first line, which that chunk checks.
                if m.start() >= end {
                    break;
                }
                let line = source.line_of_offset(m.start() as u64);
                let content = source.raw_bytes(line).unwrap_or_default();
                let content_end = source.line_start(line) as usize + content.len();
                // `a\s+b` or `\n` can reach into the terminator or next line;
                // such a hit only counts if the line matches on its own. So
                // does one that starts before its line: between records
                // (a separator, blank lines), not in one.
                let need_verify =
                    always_verify || m.end() > content_end || (m.start() as u64) < source.line_start(line);
                let ok = !need_verify || verify(&mut Event::with_raw(source, line, &content));
                if ok {
                    out.push(line);
                }
                pos = source.line_start(line + 1) as usize;
            }
            progress.add((end - start) as u64);
            Ok(out)
        })
        .collect::<Result<_>>()?;

    Ok(parts.concat())
}

fn scan_lines(
    source: &dyn LogSource,
    pred: &(dyn Fn(&mut Event<'_>) -> bool + Sync),
    progress: &Progress,
) -> Result<Vec<LineNo>> {
    let n = source.line_count();
    let tasks: Vec<Range<LineNo>> =
        (0..n.div_ceil(LINES_PER_TASK)).map(|t| t * LINES_PER_TASK..((t + 1) * LINES_PER_TASK).min(n)).collect();

    let parts: Vec<Vec<LineNo>> = tasks
        .into_par_iter()
        .map(|range| {
            if progress.is_cancelled() {
                return Err(crate::Error::Cancelled);
            }
            let len = range.end - range.start;
            let v = range.filter(|&l| pred(&mut Event::from_source(source, l))).collect();
            progress.add(len);
            Ok(v)
        })
        .collect::<Result<_>>()?;
    Ok(parts.concat())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::input::mem::{MemSource, Row};
    use crate::{Level, TextFile};

    fn regex_filter(pat: &str, opts: MatcherOptions) -> Filter {
        Filter::Regex(Matcher::new(pat, opts).unwrap())
    }

    /// Lines with times (seconds), for `before`, `after` and `around`.
    pub(crate) struct Timed(pub Vec<(Option<f64>, &'static str)>);

    impl LogSource for Timed {
        fn name(&self) -> &str {
            "timed"
        }
        fn line_count(&self) -> LineNo {
            self.0.len() as LineNo
        }
        fn line_bytes(&self, line: LineNo) -> Option<std::borrow::Cow<'_, [u8]>> {
            self.0.get(line as usize).map(|r| std::borrow::Cow::Borrowed(r.1.as_bytes()))
        }
        fn schema(&self) -> &[FieldDef] {
            &[]
        }
        fn field(&self, _: LineNo, _: crate::FieldId) -> Option<crate::FieldValue<'_>> {
            None
        }
        fn time(&self, line: LineNo) -> Option<f64> {
            self.0.get(line as usize)?.0
        }
    }

    /// The lines around a condition, by time: before it, after it, both;
    /// windows that overlap merge; a line without a time is in none.
    #[test]
    fn lines_before_after_and_around_a_condition() {
        let src = Timed(vec![
            (Some(0.0), "boot"),
            (Some(10.0), "speed 50"),
            (Some(25.0), "speed 80"),
            (Some(30.0), "crash: watchdog"),
            (None, "  at frame 2"),
            (Some(31.0), "restart"),
            (Some(40.0), "speed 20"),
            (Some(70.0), "crash: panic"),
            (Some(100.0), "idle"),
        ]);
        let q = |s: &str| run_on(&src, &Filter::Query(Query::compile(s).unwrap_or_else(|e| panic!("{s}: {e}"))));
        assert_eq!(q("before(10s, /crash/)"), [2, 3, 7]);
        assert_eq!(q("before(10s, /crash/) AND NOT /crash/"), [2]);
        assert_eq!(q("after(5s, /crash/)"), [3, 5, 7]);
        assert_eq!(q("around(30s, 10s, /panic/)"), [6, 7]);
        // Window edges count; two windows overlapping are one.
        assert_eq!(q("around(20s, 1s, /crash/)"), [1, 2, 3, 5, 7]);
        assert_eq!(q("around(40s, 1s, /crash/)"), [0, 1, 2, 3, 5, 6, 7]);
        assert_eq!(q("before(1m, /panic/) AND /speed/"), [1, 2, 6]);
        // Windows apart from the line (a negative side): 10 to 5 s before
        // each crash, 1 to 10 s after; overlapping ones still merge.
        assert_eq!(q("around(10s, -5s, /crash/)"), [2]);
        assert_eq!(q("around(-1s, 10s, /crash/)"), [5, 6]);
        assert_eq!(q("around(30s, -20s, /crash/)"), [0, 1, 6]);
        assert_eq!(q("around(50s, -5s, /crash/)"), [0, 1, 2, 3, 5, 6]);
        // `window(FROM, TO, X)` says the same with signed offsets.
        assert_eq!(q("window(-10s, -5s, /crash/)"), q("around(10s, -5s, /crash/)"));
        assert_eq!(q("window(1s, 10s, /crash/)"), q("around(-1s, 10s, /crash/)"));
        assert_eq!(q("window(-10s, 0, /crash/)"), q("before(10s, /crash/)"));
        assert_eq!(q("window(0, 5s, /crash/)"), q("after(5s, /crash/)"));
        assert_eq!(q("window(-10s, -5s, /crash/)"), [2]);
        // Nested, and with the rest of the language.
        assert_eq!(q("after(1s, before(5s, /crash: w/))"), [2, 3, 5]);
        assert_eq!(q("before(0s, /nothing/)"), Vec::<LineNo>::new());
        // A source without times: an error naming the window.
        let plain = TextFile::from_bytes("t", b"a crash\nb\n".to_vec());
        let f = Filter::Query(Query::compile("before(5s, /crash/)").unwrap());
        let e = search(&plain, &f, &Progress::new()).unwrap_err().to_string();
        assert!(e.contains("needs times") && e.contains("/crash/"), "{e}");
    }

    /// A filter as NFD keeps the same lines, whichever kind it is.
    #[test]
    fn a_filter_as_nfd_keeps_its_lines() {
        let src = TextFile::from_bytes("t", b"a/b x\nA/B y\nc.d\nplain\n".to_vec());
        let filters = [
            regex_filter("a/b", MatcherOptions { case_insensitive: true, ..Default::default() }),
            regex_filter("c.d", MatcherOptions { fixed_string: true, ..Default::default() }),
            regex_filter("plain", MatcherOptions { invert: true, ..Default::default() }),
            Filter::Query(Query::compile("raw ~ /x|y/").unwrap()),
        ];
        for f in &filters {
            let again = Filter::Query(Query::compile(&f.nfd()).unwrap());
            assert_eq!(run_on(&src, f), run_on(&src, &again), "{}", f.nfd());
        }
        assert_eq!(filters[3].nfd(), "raw ~ /x|y/");
    }

    /// Naive reference: render every line and evaluate it on its own,
    /// sequentially, with fields read straight from the source.
    pub(crate) fn naive(source: &dyn LogSource, f: &Filter) -> Vec<LineNo> {
        let f = f.bind(source.schema()).unwrap().prepare(source, &Progress::new()).unwrap();
        (0..source.line_count())
            .filter(|&l| {
                let raw = source.raw_bytes(l).unwrap();
                f.matches(&mut Event::with_raw(source, l, &raw))
            })
            .collect()
    }

    /// Run through the engine and cross-check against naive per-line eval.
    pub(crate) fn run_on(source: &dyn LogSource, f: &Filter) -> Vec<LineNo> {
        let fast = search(source, f, &Progress::new()).unwrap().lines;
        assert_eq!(fast, naive(source, f), "fast and naive paths disagree");
        fast
    }

    fn run_filter(text: &str, f: &Filter) -> Vec<LineNo> {
        run_on(&TextFile::from_bytes("t", text.as_bytes().to_vec()), f)
    }

    fn run(text: &str, pat: &str, opts: MatcherOptions) -> Vec<LineNo> {
        run_filter(text, &regex_filter(pat, opts))
    }

    const LOG: &str = "INFO start\nWARN disk 91%\nERROR io failed\ninfo again\r\nERROR net down\n";

    #[test]
    fn simple_regex() {
        assert_eq!(run(LOG, "ERROR", Default::default()), [2, 4]);
        assert_eq!(run(LOG, r"\d+%", Default::default()), [1]);
    }

    #[test]
    fn anchors_respect_lines_and_crlf() {
        assert_eq!(run(LOG, "^info again$", Default::default()), [3]);
        assert_eq!(run(LOG, "down$", Default::default()), [4]);
    }

    #[test]
    fn case_insensitive_and_fixed() {
        let ci = MatcherOptions { case_insensitive: true, ..Default::default() };
        assert_eq!(run(LOG, "info", ci), [0, 3]);
        let fixed = MatcherOptions { fixed_string: true, ..Default::default() };
        assert_eq!(run("a.b\naxb\n", "a.b", fixed), [0]);
    }

    #[test]
    fn invert() {
        let inv = MatcherOptions { invert: true, ..Default::default() };
        assert_eq!(run(LOG, "ERROR", inv), [0, 1, 3]);
    }

    #[test]
    fn no_cross_line_false_positives() {
        assert_eq!(run("foo\nbar\nfoo bar\n", r"foo\s+bar", Default::default()), [2]);
        assert!(run("a\r\nb\n", r"\n", Default::default()).is_empty());
        assert!(run("a\r\nb\n", r"\r", Default::default()).is_empty());
    }

    #[test]
    fn empty_match_pattern_hits_every_line() {
        assert_eq!(run("a\nb\n\n", "x*", Default::default()), [0, 1, 2]);
    }

    #[test]
    fn dsl_queries_use_both_paths() {
        let log = "[INFO] SSL ok\n[ERROR] SSL bad\n[ERROR] disk\n[ERROR] SSL healthcheck\n[FATAL] CERT\n";
        let q = |s| Filter::Query(Query::compile(s).unwrap());
        // prefilter path
        assert_eq!(run_filter(log, &q("level >= ERROR AND raw ~ /SSL|CERT/ AND NOT raw ~ /healthcheck/")), [1, 4]);
        // per-line path
        assert_eq!(run_filter(log, &q("level >= ERROR")), [1, 2, 3, 4]);
        assert_eq!(run_filter(log, &q("level == INFO OR /disk/")), [0, 2]);
    }

    #[test]
    fn bookmarks_are_a_field() {
        let log = "[INFO] boot
[ERROR] disk
[INFO] fan on
[WARN] hot
[ERROR] reset
";
        let mut marks = crate::Bookmarks::default();
        marks.toggle(0);
        marks.toggle(3);
        marks.set_name(3, "hot spot");
        marks.set_note(3, "compare with the fan log");
        let marks = std::sync::Arc::new(marks);
        let q = |s: &str| Filter::Query(Query::compile(s).unwrap()).with_bookmarks(&marks);
        assert_eq!(run_filter(log, &q("bookmark")), [0, 3]);
        assert_eq!(run_filter(log, &q("level >= ERROR OR bookmark")), [0, 1, 3, 4]);
        assert_eq!(run_filter(log, &q("NOT bookmark AND level >= WARN")), [1, 4]);
        // == / != on the name; ~ on the name or the note.
        assert_eq!(run_filter(log, &q("bookmark == B1")), [0]);
        assert_eq!(run_filter(log, &q("BOOKMARK == \"hot spot\"")), [3]);
        assert_eq!(run_filter(log, &q("bookmark != B1")), [1, 2, 3, 4]);
        assert_eq!(run_filter(log, &q("bookmark ~ /FAN/i")), [3]);
        assert_eq!(run_filter(log, &q("bookmark ~ \"spot\"")), [3]);
        assert_eq!(run_filter(log, &q("bookmark !~ /fan/")), [0, 1, 2, 4]);
        // With a regex too: the prefilter path.
        assert_eq!(run_filter(log, &q("/fan|hot/ AND NOT bookmark")), [2]);
        // Without bookmarks given, no line has one.
        let bare = Filter::Query(Query::compile("bookmark OR /disk/").unwrap());
        assert!(bare.uses_bookmarks());
        assert_eq!(run_filter(log, &bare), [1]);
        assert!(!Filter::Query(Query::compile("level >= WARN").unwrap()).uses_bookmarks());
    }

    #[test]
    fn text_searches_as_nfd_find_the_same_lines() {
        let log = "a/b \"q\" x\nA.B\nback\\slash\nplain\nfoo bar\nFoo  Bar\n";
        let cases = [
            ("a/b", false, false, false),
            ("\"q\"", true, false, false),
            ("back\\", true, false, false),
            ("a.b", true, true, false),
            ("a.b", false, true, false),
            (r"back\\", false, false, false),
            (r"foo\s+bar", false, true, true),
            ("plain", true, false, true),
        ];
        for (pat, fixed, ci, invert) in cases {
            let o = MatcherOptions { fixed_string: fixed, case_insensitive: ci, invert };
            let nfd = text_to_nfd(pat, &o);
            let q = Filter::Query(Query::compile(&nfd).unwrap_or_else(|e| panic!("{nfd}: {e}")));
            assert_eq!(run_filter(log, &q), run(log, pat, o.clone()), "{pat} {o:?} -> {nfd}");
        }
        assert_eq!(text_to_nfd("a\"b", &MatcherOptions { fixed_string: true, ..Default::default() }), r#""a\"b""#);
    }

    #[test]
    fn many_chunks() {
        let mut s = String::new();
        for i in 0..200_000 {
            s.push_str(&format!("{i:08} {} payload payload payload\n", if i % 997 == 0 { "ERROR" } else { "INFO" }));
        }
        let hits = run(&s, "ERROR", Default::default());
        assert_eq!(hits.len(), 200_000_usize.div_ceil(997));
        assert!(hits.iter().all(|l| l % 997 == 0));
    }

    /// Review finding R-ENG-1: a pattern that can match empty at a line
    /// start (`^$`, `^`, `x*`) must not report the first line of the next
    /// chunk, nor report it twice. The fast path is compared to the naive one.
    #[test]
    fn empty_matches_at_chunk_ends() {
        let mut s = String::new();
        for i in 0..200_000 {
            s.push_str(&format!("{i:08} payload payload payload payload\n"));
            if i % 50_000 == 49_999 {
                s.push('\n');
            }
        }
        for pat in ["^$", "^", "x*", "^\\s*$"] {
            let f = regex_filter(pat, Default::default());
            let src = TextFile::from_bytes("t", s.clone().into_bytes());
            assert_eq!(run_on(&src, &f), naive(&src, &f), "{pat}");
        }
    }

    #[test]
    fn highlight_spans_merge() {
        let f = Filter::Query(Query::compile("/ab/ AND /bc/").unwrap());
        assert_eq!(f.highlighter().spans(b"xabcx ab"), [1..4, 6..8]);
        assert!(
            regex_filter("x", MatcherOptions { invert: true, ..Default::default() })
                .highlighter()
                .spans(b"x")
                .is_empty()
        );
    }

    fn mem() -> MemSource {
        let row = |text, apid, mcnt, level| Row { text, apid, mcnt, level };
        MemSource::new(vec![
            row("nav start", Some("NAV"), Some(1), Some(Level::Info)),
            row("[ERROR] text says error", Some("NAV"), Some(2), Some(Level::Debug)),
            row("disk full", Some("STOR"), Some(3), Some(Level::Error)),
            row("no header", None, None, None),
            row("[WARN] nav slow", Some("NAV"), Some(0x10), Some(Level::Warn)),
        ])
    }

    fn q(s: &str) -> Filter {
        Filter::Query(Query::compile(s).unwrap())
    }

    #[test]
    fn source_fields() {
        let src = mem();
        assert_eq!(run_on(&src, &q(r#"apid == "NAV""#)), [0, 1, 4]);
        assert_eq!(run_on(&src, &q("apid == NAV")), [0, 1, 4]);
        // Lines without a value only satisfy != and !~.
        assert_eq!(run_on(&src, &q("apid != NAV")), [2, 3]);
        assert_eq!(run_on(&src, &q("apid ~ /^ST/")), [2]);
        assert_eq!(run_on(&src, &q("apid !~ /^ST/")), [0, 1, 3, 4]);
        assert_eq!(run_on(&src, &q("mcnt >= 2 AND mcnt < 0x10")), [1, 2]);
        assert_eq!(run_on(&src, &q("mcnt != 3")), [0, 1, 3, 4]);
        assert_eq!(run_on(&src, &q("APID == NAV AND raw ~ /slow/")), [4]);
        assert_eq!(run_on(&src, &q("apid == STOR OR /start/")), [0, 2]);
    }

    #[test]
    fn supplied_level_wins_over_text() {
        let src = mem();
        // Line 1 says ERROR in its text but the source says DEBUG; line 3
        // has no supplied level, so it gets none (no guessing from text).
        assert_eq!(run_on(&src, &q("level >= ERROR")), [2]);
        assert_eq!(run_on(&src, &q("level != INFO")), [1, 2, 3, 4]);
    }

    #[test]
    fn header_only_filter_renders_nothing() {
        let src = mem();
        let hits = search(&src, &q("apid == NAV AND level >= WARN AND mcnt > 1"), &Progress::new()).unwrap();
        assert_eq!(hits.lines, [4]);
        assert_eq!(src.renders.load(std::sync::atomic::Ordering::Relaxed), 0);
        // A regex does need the text, but only for lines that pass the
        // cheaper header conditions first.
        search(&src, &q("raw ~ /nav/ AND apid == NAV AND level >= WARN"), &Progress::new()).unwrap();
        assert_eq!(src.renders.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn regex_filter_on_rendered_source() {
        assert_eq!(run_on(&mem(), &regex_filter("nav", Default::default())), [0, 4]);
        let inv = MatcherOptions { invert: true, case_insensitive: true, ..Default::default() };
        assert_eq!(run_on(&mem(), &regex_filter("nav", inv)), [1, 2, 3]);
    }

    #[test]
    fn unknown_field_is_a_search_error() {
        let text = TextFile::from_bytes("t", b"a\n".to_vec());
        let e = search(&text, &q("apid == NAV"), &Progress::new()).unwrap_err();
        assert!(matches!(e, crate::Error::Query(ref d) if d.msg.contains("unknown field 'apid'")), "{e:?}");
    }

    fn signals(specs: &[&str]) -> crate::Signals {
        let mut s = crate::Signals::default();
        specs.iter().for_each(|sp| s.set(crate::SignalDef::parse_spec(sp).unwrap()));
        s
    }

    fn sq(s: &str, sig: &crate::Signals) -> Filter {
        Filter::Query(Query::compile(s).unwrap().with_signals(sig).unwrap())
    }

    // Events: v at 0 (10), 2 (55), 4 (0x40), 5 (70), 6 (70 again); row 3's
    // "fast" isn't a number. gear at 0 (P), 2 (D), 3 (D again), 4 (N), 6 (N again).
    const SIGNAL_LOG: &str = "v=10 gear=P\nboot\nv=55 gear=D\nv=fast gear=D\nv=0x40 gear=N\nWARN v=70\nv=70 gear=N\n";

    #[test]
    fn signal_states_hold_until_the_next_event() {
        let sig = signals(&[r"v=/v=(?<v>\S+)/", r"gear:enum=/gear=(?<gear>\w+)/"]);
        let run = |s: &str| run_filter(SIGNAL_LOG, &sq(s, &sig));
        assert_eq!(run("@v > 50"), [2, 3, 4, 5, 6]);
        assert_eq!(run("@v.state >= 50 AND @v.state < 0x46"), [2, 3, 4]);
        assert_eq!(run("@v != 10"), [2, 3, 4, 5, 6]);
        assert_eq!(run("@gear == D"), [2, 3]);
        assert_eq!(run("@gear ~ /D|N/"), [2, 3, 4, 5, 6]);
        assert_eq!(run("@gear !~ /D/"), [0, 1, 4, 5, 6]);
        // The state on lines that don't mention it.
        assert_eq!(run("/boot/ AND @gear == P"), [1]);
        assert_eq!(run("/WARN/ AND @v > 50 AND @gear == N"), [5]);
        assert_eq!(run("@gear == D OR level >= WARN"), [2, 3, 5]);
        assert_eq!(run("NOT @v > 10"), [0, 1]);
        // Before the first event there is no state.
        let late = signals(&[r"g:enum=/gear=(?<g>D)/"]);
        assert_eq!(run_filter(SIGNAL_LOG, &sq("@g != D", &late)), [0, 1]);
    }

    #[test]
    fn signal_events_and_changes() {
        let sig = signals(&[r"v=/v=(?<v>\S+)/", r"gear:enum=/gear=(?<gear>\w+)/"]);
        let run = |s: &str| run_filter(SIGNAL_LOG, &sq(s, &sig));
        assert_eq!(run("@v.event > 50"), [2, 4, 5, 6]);
        // Rows without an event (no capture, or not a number) only satisfy != and !~.
        assert_eq!(run("@v.event != 10"), [1, 2, 3, 4, 5, 6]);
        assert_eq!(run("@v.event"), [0, 2, 4, 5, 6]);
        assert_eq!(run("NOT @v.event"), [1, 3]);
        assert_eq!(run("@gear.event == D"), [2, 3]);
        assert_eq!(run("@gear.event !~ /D/"), [0, 1, 4, 5, 6]);
        // The first event changes the state; a repeated value doesn't.
        assert_eq!(run("@gear.changed"), [0, 2, 4]);
        assert_eq!(run("@v.changed"), [0, 2, 4, 5]);
        assert_eq!(run("@gear.changed == D"), [2]);
        assert_eq!(run("@gear.event AND NOT @gear.changed"), [3, 6]);
        // Events and states together: warnings that report v while in N.
        assert_eq!(run("level >= WARN AND @v.event AND @gear == N"), [5]);
    }

    #[test]
    fn captured_times_roll_over_midnight() {
        let log = "23:59:58 start
more
23:59:59.5 tick
00:00:01 after midnight
last
";
        let sig = signals(&[r"t:time=/^(?<t>\d\d:\d\d:\d\d(\.\d+)?)/"]);
        let run = |s: &str| run_filter(log, &sq(s, &sig));
        // A time of day compares with the value's time of day.
        assert_eq!(run(r#"@t >= "23:59:59""#), [2]);
        assert_eq!(run(r#"@t < "00:00:05""#), [3, 4]);
        assert_eq!(run(r#"@t.event < "00:00:05""#), [3]);
        // The events know the day: 00:00:01 is after 23:59:59.5.
        let text = TextFile::from_bytes("t", log.as_bytes().to_vec());
        let def = sig.get("t").unwrap();
        let series = def.series(&text, &Progress::new()).unwrap();
        let times: Vec<String> = series.iter().map(|(r, v)| format!("{r} {}", def.format(v))).collect();
        assert_eq!(times, ["0 23:59:58.000000", "2 23:59:59.500000", "3 00:00:01.000000 +1d"]);
        // The tab's clock: the time signal's state at each line.
        let clock = crate::Clock::of(&text, &sig);
        assert!(matches!(&clock, crate::Clock::Signal(d) if d.name() == "t"));
        assert_eq!(clock.at(&text, Some(&series), 4), Some(86_401.0));
        assert!(matches!(crate::Clock::of(&text, &crate::Signals::default()), crate::Clock::Lines));
        // A time signal without events (its regex doesn't fit) isn't the clock.
        let mut both = signals(&[r"bad:time=/^\[(?<bad>[^\]]+)\]/"]);
        both.set(sig.get("t").unwrap().as_ref().clone());
        assert!(
            matches!(crate::Clock::of(&text, &both), crate::Clock::Signal(d) if d.name() == "bad"),
            "not known yet"
        );
        both.get("bad").unwrap().series(&text, &Progress::new()).unwrap();
        assert!(matches!(crate::Clock::of(&text, &both), crate::Clock::Signal(d) if d.name() == "t"));
    }

    /// `.elapsed` / `.remaining` (owner, 2026-12-11): seconds since the
    /// value last changed (a repeated value doesn't reset it), until it
    /// changes again; none after the last change, or without a state.
    #[test]
    fn seconds_in_a_state() {
        let src = Timed(vec![
            (Some(0.0), "gear=P"),
            (Some(5.0), "x"),
            (Some(10.0), "gear=D"),
            (Some(20.0), "gear=D"),
            (None, "  no time"),
            (Some(30.0), "y"),
            (Some(40.0), "gear=N"),
            (Some(41.0), "z"),
        ]);
        let sig = signals(&[r"gear:enum=/gear=(?<gear>\w)/"]);
        let run = |s: &str| run_on(&src, &sq(s, &sig));
        // A repeated D (row 3) doesn't start it again; row 4 has no time.
        assert_eq!(run("@gear.elapsed >= 10s"), [3, 5]);
        assert_eq!(run("@gear.elapsed < 500ms"), [0, 2, 6]);
        assert_eq!(run("@gear == D AND @gear.elapsed > 15"), [5]);
        assert_eq!(run("@gear.remaining <= 10s"), [0, 1, 5]);
        assert_eq!(run("NOT @gear.remaining > 0"), [4, 6, 7]);
        assert_eq!(run("@gear.elapsed == 1m"), Vec::<LineNo>::new());

        // A state doesn't carry into the next file: b starts without one.
        let part = |rows: Vec<(Option<f64>, &'static str)>| -> Box<dyn LogSource> { Box::new(Timed(rows)) };
        let both = crate::input::concat::Concat::new(vec![
            part(vec![(Some(0.0), "gear=D"), (Some(5.0), "x")]),
            part(vec![(Some(10.0), "y"), (Some(12.0), "gear=D"), (Some(20.0), "z")]),
        ])
        .unwrap();
        assert_eq!(run_on(&both, &sq("@gear.elapsed >= 0", &sig)), [0, 1, 3, 4]);
        assert_eq!(run_on(&both, &sq("@gear.elapsed >= 8s", &sig)), [4]);
        assert_eq!(run_on(&both, &sq("@gear.remaining <= 5s", &sig)), [1]);
    }

    #[test]
    fn a_state_stays_in_its_file() {
        let part =
            |name, text: &str| -> Box<dyn LogSource> { Box::new(TextFile::from_bytes(name, text.as_bytes().to_vec())) };
        let both =
            crate::input::concat::Concat::new(vec![part("a", "gear=D\nx\n"), part("b", "y\ngear=P\nz\n")]).unwrap();
        let sig = signals(&[r"gear:enum=/gear=(?<gear>\w)/"]);
        assert_eq!(run_on(&both, &sq("@gear == D", &sig)), [0, 1]);
        assert_eq!(run_on(&both, &sq("@gear != D", &sig)), [2, 3, 4]);
        assert_eq!(run_on(&both, &sq("/gear/ AND @gear.changed", &sig)), [0, 3]);
        assert_eq!(run_on(&both, &sq("@gear.event", &sig)), [0, 3]);
    }

    #[test]
    fn the_first_line_per_file_or_lifecycle() {
        let part =
            |name, text: &str| -> Box<dyn LogSource> { Box::new(TextFile::from_bytes(name, text.as_bytes().to_vec())) };
        let a = "boot\nver 1.2\nver 1.2\nreset\nx\nver 1.2\n";
        let both = crate::input::concat::Concat::new(vec![part("a", a), part("b", "ver 1.3\ny\nver 1.3\n")]).unwrap();
        let none = crate::Signals::default();
        // Per file of the view.
        assert_eq!(run_on(&both, &sq("first(/ver/)", &none)), [1, 6]);
        assert_eq!(run_on(&both, &sq("/ver/ AND NOT first(/ver/)", &none)), [2, 5, 8]);
        assert_eq!(run_on(&both, &sq("first(/ver/) OR /boot|reset/", &none)), [0, 1, 3, 6]);
        assert_eq!(run_on(&both, &sq("first(/nothing/)", &none)), Vec::<LineNo>::new());
        assert_eq!(run_on(&TextFile::from_bytes("t", a.as_bytes().to_vec()), &sq("first(/ver/)", &none)), [1]);
        // Per run of a lifecycle; `@run` names it too. A run goes on into
        // the next file until another starts, and lines before the first
        // run are in none.
        let sig = signals(&["lifecycle run: lines /boot|reset/; start /boot|reset/"]);
        assert_eq!(run_on(&both, &sq("first(/ver/, run)", &sig)), [1, 5]);
        assert_eq!(run_on(&both, &sq("first(/ver/, @run)", &sig)), [1, 5]);
        let late = crate::input::concat::Concat::new(vec![part("c", "ver 0.9\nboot\nver 1.0\n")]).unwrap();
        assert_eq!(run_on(&late, &sq("first(/ver/, run)", &sig)), [2]);
        // Nested.
        assert_eq!(run_on(&both, &sq("first(first(/ver/) AND /1.3/)", &none)), [6]);
    }

    #[test]
    fn first_on_a_view_sorted_by_time() {
        let part = |rows: Vec<(Option<f64>, &'static str)>| -> Box<dyn LogSource> { Box::new(Timed(rows)) };
        let inner = crate::input::concat::Concat::new(vec![
            part(vec![(Some(5.0), "ver a"), (Some(20.0), "ver a")]),
            part(vec![(Some(1.0), "ver b"), (Some(10.0), "ver b")]),
        ])
        .unwrap();
        let merged = crate::input::merged::Merged::new(inner, &Progress::new()).unwrap();
        // Rows by time: ver b (1), ver a (5), ver b (10), ver a (20).
        let f = sq("first(/ver/)", &crate::Signals::default());
        assert_eq!(run_on(&merged, &f), [0, 1]);
    }

    #[test]
    fn signals_on_source_fields() {
        // Captured from a field, and limited by a field condition.
        let sig = signals(&[r"a(x):enum=apid ~ /^(?<x>.)/", r"n:enum=apid == NAV AND /(?<n>\w+)$/"]);
        let src = mem();
        assert_eq!(run_on(&src, &sq("@a == S", &sig)), [2, 3]);
        assert_eq!(run_on(&src, &sq("@a.event == S", &sig)), [2]);
        assert_eq!(run_on(&src, &sq("@a != N", &sig)), [2, 3]);
        assert_eq!(run_on(&src, &sq("@n ~ /start|slow/", &sig)), [0, 4]);
        assert_eq!(run_on(&src, &sq("@n == error AND NOT @n.event", &sig)), [2, 3]);
    }

    #[test]
    fn signal_errors_at_search() {
        let text = TextFile::from_bytes("t", b"a\n".to_vec());
        // Not resolved against the tab's signals.
        let e = search(&text, &q("@v > 1"), &Progress::new()).unwrap_err();
        assert!(matches!(e, crate::Error::Query(ref d) if d.msg.contains("unknown signal '@v'")), "{e:?}");
        // The signal's own query doesn't fit the source.
        let sig = signals(&[r"v=apid == NAV AND /(?<v>\d)/"]);
        let e = search(&text, &sq("/a/ AND @v > 1", &sig), &Progress::new()).unwrap_err();
        assert!(
            matches!(e, crate::Error::Query(ref d) if d.pos == 8 && d.msg.starts_with("signal '@v': unknown field 'apid'")),
            "{e:?}"
        );
    }
}
