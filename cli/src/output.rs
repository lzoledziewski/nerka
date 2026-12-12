//! What `filter` and `search` print.

use super::*;

/// Lines as `filter`, `search` print them: `-m` and `--skip` applied, as
/// text (`LINE:` or `FILE:LINE:` prefixes, as grep prints them) or JSON
/// Lines ([`agent::line`]).
pub(crate) struct Printer<'a> {
    o: &'a OutputArgs,
    view: &'a Opened,
    at: Box<dyn Fn(LineNo) -> (usize, LineNo) + 'a>,
    names: Vec<String>,
    fields: agent::Fields,
    /// Lines offered so far, printed or not.
    seen: u64,
    printed: u64,
    /// The last line printed (for `--` between windows apart).
    last: Option<LineNo>,
    /// The query: a record says which of its lines match (`match_line`).
    matches: Option<nerka_core::Highlighter>,
}

impl<'a> Printer<'a> {
    fn new(o: &'a OutputArgs, view: &'a Opened) -> Result<Self> {
        let f = &*view.source;
        let fields = agent::Fields::parse(&o.json.fields, f).map_err(|e| anyhow::anyhow!("--fields: {e}"))?;
        let names = view.paths.iter().map(|p| p.display().to_string()).collect();
        Ok(Printer { o, view, at: Box::new(locator(f)), names, fields, seen: 0, printed: 0, last: None, matches: None })
    }

    /// Print `row` if it is past `--skip` and within `-m`. `mark`: whether
    /// it is a match (`filter --before / --after`); `queries`: the pack
    /// queries that matched it.
    fn line(&mut self, out: &mut impl Write, row: LineNo, mark: Option<bool>, queries: &[&str]) -> Result<()> {
        let i = self.seen;
        self.seen += 1;
        if i < self.o.skip || self.o.max.is_some_and(|m| self.printed >= m) {
            return Ok(());
        }
        self.printed += 1;
        let f = &*self.view.source;
        let (k, line) = (self.at)(row);
        if self.o.json.json {
            let mut v = agent::line(f, row, &self.names[k], line, &self.fields);
            if let Some((at, n)) = self.matches.as_ref().and_then(|h| agent::record_matches(f, row, h)) {
                v.push("match_line", at + 1).push("matches", n);
            }
            agent::cut_raw(&mut v, self.o.json.width);
            if let Some(m) = mark {
                v.push("match", m);
            }
            if !queries.is_empty() {
                v.push("queries", queries.iter().map(|q| Value::from(*q)).collect::<Vec<_>>());
            }
            writeln!(out, "{v}")?;
        } else {
            if let Some(m) = mark {
                if self.last.is_some_and(|p| row > p + 1) {
                    out.write_all(b"--\n")?;
                }
                out.write_all(if m { b">" } else { b" " })?;
            }
            if self.view.paths.len() > 1 {
                write!(out, "{}:", self.names[k])?;
                if !self.o.no_line_numbers {
                    write!(out, "{}:", line + 1)?;
                }
            } else if !self.o.no_line_numbers {
                // The file's line (a record's first: owner, 2026-11-25).
                write!(out, "{}:", line + 1)?;
            }
            if !queries.is_empty() {
                write!(out, "[{}] ", queries.join(","))?;
            }
            let bytes = f.line_bytes(row).unwrap_or_default();
            let width = self.o.json.width;
            if width > 0 && bytes.len() > width {
                // At most `width` characters of its first line (a record's
                // other lines: `…`).
                let text = String::from_utf8_lossy(&bytes);
                let end = text.char_indices().enumerate().find(|&(n, (_, c))| n == width || c == '\n');
                match end {
                    Some((_, (end, _))) => write!(out, "{}…", text[..end].trim_end_matches('\r'))?,
                    None => out.write_all(&bytes)?,
                }
            } else {
                out.write_all(&bytes)?;
            }
            out.write_all(b"\n")?;
        }
        self.last = Some(row);
        Ok(())
    }

    /// How many lines `-m` left out: `{"more": N, "skip": K}` last in
    /// JSON, a note on stderr in text.
    fn finish(&self, out: &mut impl Write) -> Result<()> {
        let next = self.o.skip + self.printed;
        let more = self.seen.saturating_sub(next);
        if more > 0 {
            if self.o.json.json {
                writeln!(out, "{}", Value::object([("more", Value::from(more)), ("skip", next.into())]))?;
            } else {
                out.flush()?;
                eprintln!("nerka: {more} more line{}: --skip {next} for the next", if more == 1 { "" } else { "s" });
            }
        }
        Ok(())
    }
}

/// `-c`: the count, as text or `{"count": N}` (pack picks: and per query).
pub(crate) fn write_count(out: &mut impl Write, o: &OutputArgs, n: u64, per_query: &[(&str, u64)]) -> Result<()> {
    if o.json.json {
        let mut v = Value::object([("count", Value::from(n))]);
        if !per_query.is_empty() {
            v.push("queries", Value::object(per_query.iter().map(|&(q, n)| (q, Value::from(n)))));
        }
        writeln!(out, "{v}")?;
    } else {
        writeln!(out, "{n}")?;
        for (q, n) in per_query {
            writeln!(out, "{q}\t{n}")?;
        }
    }
    Ok(())
}

/// `build` gets the opened source (its fields, its time), so query errors about
/// unknown fields point into the query like syntax errors do. Returns the
/// number of matches.
pub(crate) fn run_filter(
    run: &Run,
    files: &[PathBuf],
    build: impl FnOnce(&Opened) -> Result<Filter>,
    o: &OutputArgs,
    out: &mut impl Write,
) -> Result<u64> {
    let view = open(run, files)?;
    let (f, t_index) = (&*view.source, view.took);
    let filter = with_marks(build(&view)?, &view)?;
    let mut p = Printer::new(o, &view)?;
    p.matches = Some(filter.highlighter());
    let t = Instant::now();
    let res = search(f, &filter, &Progress::new())?;
    let t_search = t.elapsed();
    if o.count {
        write_count(out, o, res.lines.len() as u64, &[])?;
    } else {
        for &l in &res.lines {
            p.line(out, l, None, &[])?;
        }
        p.finish(out)?;
    }
    if o.stats {
        out.flush()?;
        eprintln!(
            "{} matches in {} lines | index {t_index:.2?} | search {t_search:.2?} ({:.0} MiB/s)",
            res.lines.len(),
            f.line_count(),
            mib_per_s(f.size_bytes(), t_search)
        );
    }
    Ok(res.lines.len() as u64)
}

/// `filter --before / --after`: every line within `before` before or
/// `after` after a match, by time (`around(…)`), the matches marked `>`
/// and `--` between windows apart, as grep's context. Returns the number
/// of matches (not of the lines around them).
pub(crate) fn run_window(
    run: &Run,
    files: &[PathBuf],
    query: &str,
    before: &str,
    after: &str,
    o: &OutputArgs,
    out: &mut impl Write,
) -> Result<u64> {
    let view = open(run, files)?;
    let (f, t_index) = (&*view.source, view.took);
    // The query alone first: its errors point into it as typed.
    let matches = with_marks(Filter::Query(compile(run, query, &view)?), &view)?;
    let around =
        with_marks(Filter::Query(compile(run, &format!("around({before}, {after}, {query})"), &view)?), &view)?;
    let mut p = Printer::new(o, &view)?;
    p.matches = Some(matches.highlighter());
    let t = Instant::now();
    let hits = search(f, &matches, &Progress::new())?;
    let res = search(f, &around, &Progress::new())?;
    let t_search = t.elapsed();
    if o.count {
        write_count(out, o, res.lines.len() as u64, &[])?;
    } else {
        for &l in &res.lines {
            p.line(out, l, Some(hits.lines.binary_search(&l).is_ok()), &[])?;
        }
        p.finish(out)?;
    }
    if o.stats {
        out.flush()?;
        eprintln!(
            "{} lines around {} matches in {} lines | index {t_index:.2?} | search {t_search:.2?}",
            res.lines.len(),
            hits.lines.len(),
            f.line_count()
        );
    }
    Ok(hits.lines.len() as u64)
}

/// Search inside the lines of `within` (every line without it). `names`
/// are the include queries' names, printed per hit; empty for a pattern.
/// Returns the number of hits.
pub(crate) fn run_search_within(
    run: &Run,
    files: &[PathBuf],
    within: Option<&str>,
    set: SearchSet,
    names: &[String],
    o: &OutputArgs,
    out: &mut impl Write,
) -> Result<u64> {
    let view = open(run, files)?;
    let (f, t_index) = (&*view.source, view.took);
    let filter =
        within.map(|q| compile(run, q, &view).and_then(|q| with_marks(Filter::Query(q), &view))).transpose()?;
    let set = SearchSet {
        include: set.include.into_iter().map(|q| with_marks(q, &view)).collect::<Result<_>>()?,
        exclude: set.exclude.into_iter().map(|q| with_marks(q, &view)).collect::<Result<_>>()?,
    };
    let mut p = Printer::new(o, &view)?;
    let t = Instant::now();
    let lines = match filter {
        Some(q) => Some(search(f, &q, &Progress::new())?.lines),
        None => None,
    };
    let t_filter = t.elapsed();
    let t = Instant::now();
    let hits = search_within(f, lines.as_deref(), &set, &Progress::new())?;
    let t_search = t.elapsed();
    if o.count {
        // A pattern has no queries to count by.
        let per: Vec<(&str, u64)> = if names.is_empty() {
            Vec::new()
        } else {
            names.iter().zip(hits.counts(names.len())).map(|(q, n)| (q.as_str(), n as u64)).collect()
        };
        write_count(out, o, hits.len() as u64, &per)?;
    } else {
        for (i, &l) in hits.lines.iter().enumerate() {
            let ids: Vec<&str> =
                if names.is_empty() { Vec::new() } else { hits.matched(i).map(|q| names[q].as_str()).collect() };
            p.line(out, l, None, &ids)?;
        }
        p.finish(out)?;
    }
    if o.stats {
        out.flush()?;
        eprintln!(
            "{} hits in {} filtered of {} lines | index {t_index:.2?} | filter {t_filter:.2?} | search {t_search:.2?}",
            hits.len(),
            lines.as_ref().map_or(f.line_count() as usize, Vec::len),
            f.line_count()
        );
    }
    Ok(hits.len() as u64)
}
