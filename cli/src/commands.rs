//! The commands: each `Cmd` arm too long to read inside `run`, and the bigger ones.

use super::*;

/// Print the lifecycles of `file` (all definitions, or the one named);
/// returns the number of findings.
pub(crate) fn lifecycles(
    run: &Run,
    files: &[PathBuf],
    name: Option<&str>,
    count: Option<&str>,
    json: bool,
    out: &mut impl Write,
) -> Result<usize> {
    use nerka_core::time::format_time;
    let view = open(run, files)?;
    let f = &*view.source;
    let signals = signals_for(run, &view);
    let mut defs: Vec<_> = signals.lifecycles().collect();
    if defs.is_empty() {
        anyhow::bail!("no lifecycle defined: use --lifecycle 'NAME: lines QUERY; reset uptime'");
    }
    if let Some(n) = name {
        defs.retain(|d| d.name().eq_ignore_ascii_case(n));
        if defs.is_empty() {
            let names: Vec<&str> = signals.lifecycles().map(|d| d.name()).collect();
            anyhow::bail!("no lifecycle '{n}' (defined: {})", names.join(", "));
        }
    }
    let hits = match count {
        Some(q) => Some(search(f, &Filter::Query(compile(run, q, &view)?), &Progress::new())?.lines),
        None => None,
    };
    let time = |t: Option<f64>| t.map(|t| format_time(t, 3)).unwrap_or_else(|| "-".into());
    let secs = |d: Option<f64>| d.map(|d| format!("{d:.1}")).unwrap_or_else(|| "-".into());
    let num = |v: Option<f64>| v.map(|v| format!("{v}")).unwrap_or_else(|| "null".into());
    let (mut rows, mut issues, mut summaries, mut findings) = (Vec::new(), Vec::new(), Vec::new(), 0);
    if !json {
        let c = if hits.is_some() { "	count" } else { "" };
        writeln!(out, "lifecycle	#	line	start	end	duration_s	outcome{c}	findings")?;
    }
    for def in defs {
        let t = Instant::now();
        let l = match def.lifecycles(f, &Progress::new()) {
            Ok(l) => l,
            // A saved one that can't run on this file is left out, said, as
            // `summary` does; one named or given here is an error (review
            // 2026-11-28 R13).
            Err(e) if name.is_none() && !given_here(run, def.name()) => {
                eprintln!("nerka: warning: lifecycle '{}': {e} (left out)", def.name());
                continue;
            }
            Err(e) => anyhow::bail!("lifecycle '{}': {e}", def.name()),
        };
        let took = t.elapsed();
        // Lines per lifecycle matching `count`.
        let counts: Option<Vec<u64>> = hits.as_ref().map(|hits| {
            let mut c = vec![0u64; l.lives.len()];
            for &row in hits {
                if let Some((i, _)) = l.at(row) {
                    c[i] += 1;
                }
            }
            c
        });
        let label = |i: usize| format!("{}#{}", def.name(), l.lives[i].number);
        findings += l.findings.len();
        for (i, x) in l.lives.iter().enumerate() {
            let notes: Vec<&str> = l.findings_of(i).map(|f| f.kind.as_str()).collect();
            if json {
                let c = counts.as_ref().map(|c| format!(", \"count\": {}", c[i])).unwrap_or_default();
                rows.push(format!(
                    "  {{\"lifecycle\": {}, \"number\": {}, \"first_line\": {}, \"last_line\": {}, \"lines\": {},                      \"started_by\": {}, \"outcome\": {}, \"marker_line\": {}, \"start\": {}, \"end\": {},                      \"duration\": {}, \"first_uptime\": {}, \"boot\": {}, \"spread\": {}{c}}}",
                    js(def.name()),
                    x.number,
                    x.first + 1,
                    x.last + 1,
                    x.lines,
                    js(x.started_by.as_str()),
                    js(x.outcome.as_str()),
                    x.marker.map_or("null".into(), |m| (m + 1).to_string()),
                    num(x.first_time),
                    num(x.last_time),
                    num(x.duration()),
                    num(x.first_uptime),
                    num(x.boot),
                    num(x.spread),
                ));
            } else {
                let c = counts.as_ref().map(|c| format!("	{}", c[i])).unwrap_or_default();
                writeln!(
                    out,
                    "{}	{}	{}	{}	{}	{}	{}{c}	{}",
                    def.name(),
                    x.number,
                    x.first + 1,
                    time(x.first_time),
                    time(x.last_time),
                    secs(x.duration()),
                    x.outcome.as_str(),
                    notes.join(", ")
                )?;
            }
        }
        for x in &l.findings {
            if json {
                issues.push(format!(
                    "  {{\"kind\": {}, \"line\": {}, \"count\": {}, \"lifecycle\": {}, \"detail\": {}}}",
                    js(x.kind.as_str()),
                    x.row + 1,
                    x.count,
                    js(&label(x.life)),
                    js(&x.detail)
                ));
            } else {
                out.flush()?;
                eprintln!("warning: {} line {}: {}: {}", label(x.life), x.row + 1, x.kind.as_str(), x.detail);
            }
        }
        summaries.push(format!("{}: {}", def.name(), l.summary()));
        if !json {
            out.flush()?;
            eprintln!("{}: {} | {took:.2?}", def.name(), l.summary());
        }
    }
    if json {
        writeln!(
            out,
            "{{\"lifecycles\": [
{}
 ],",
            rows.join(
                ",
"
            )
        )?;
        writeln!(
            out,
            " \"issues\": [
{}
 ],",
            issues.join(
                ",
"
            )
        )?;
        let s: Vec<String> = summaries.iter().map(|s| js(s)).collect();
        writeln!(out, " \"summary\": [{}]}}", s.join(", "))?;
    }
    Ok(findings)
}

/// Run the checks on `files`: the saved ones that are on (nerka-gui's
/// ✔ Checks) and every `--check` (which replaces a saved one of its name),
/// or only the one named (on or off); returns how many results are issues.
pub(crate) fn checks(
    run: &Run,
    files: &[PathBuf],
    name: Option<&str>,
    json: bool,
    evidence: usize,
    packs: &[PathBuf],
    out: &mut impl Write,
) -> Result<usize> {
    use nerka_core::check::{Checks, Verdict};
    let mut all = run_checks(run, true)?;
    if all.is_empty() {
        let saved = (nerka_core::saved::checks_path().filter(|_| run.saved))
            .map(|p| format!(", or save them in nerka-gui's ✔ Checks ({})", p.display()))
            .unwrap_or_default();
        anyhow::bail!("no check defined: use --check 'NAME: lines QUERY; TEST'{saved}");
    }
    let names = |all: &Checks| all.iter().map(|d| d.name().to_owned()).collect::<Vec<_>>().join(", ");
    match name {
        // The one named runs, on or off.
        Some(n) => match all.get(n) {
            None => anyhow::bail!("no check '{n}' (defined: {})", names(&all)),
            Some(d) if !d.is_on() => {
                let d = d.clone().with_on(true);
                all.set(d);
            }
            Some(_) => {}
        },
        None if all.iter().all(|d| !d.is_on()) => {
            anyhow::bail!("every check is off ({}): name one with -n, or switch them on in nerka-gui", names(&all))
        }
        None => {}
    }
    let lib = if all.iter().any(|d| !d.unresolved().is_empty()) { library(run, packs)? } else { Default::default() };
    let view = open(run, files)?;
    let f = &*view.source;
    // Lines as every other output numbers them: each file's own (records
    // by their first line), the file named when there are several (review
    // 2026-11-28: `check` said view rows).
    let names: Vec<String> = view.paths.iter().map(|p| p.display().to_string()).collect();
    let v = agent::View { source: f, files: &names, compact: names.len() == 1, width: 0, matches: None };
    let at = |row: LineNo| {
        let (file, line) = agent::locator(f)(row);
        if names.len() > 1 { format!("{}:{}", names[file], line + 1) } else { format!("line {}", line + 1) }
    };
    let signals = signals_for(run, &view);
    // Every check runs (one may use another's signal); the named one shows.
    let t = Instant::now();
    let ran = all.run_all(f, &signals, &lib, &Progress::new())?;
    let took = t.elapsed();
    let (mut issues, mut rows) = (0, Vec::new());
    // Time goes backward for a check on times: one warning (owner, 2026-11-10).
    let mut back = false;
    if !json {
        writeln!(out, "check	kind	scope	result")?;
    }
    for (n, r) in ran.results {
        if name.is_some_and(|want| !n.eq_ignore_ascii_case(want)) {
            continue;
        }
        let r = match r {
            Ok(r) => r,
            // As a lifecycle above (review 2026-11-28 R13).
            Err(e) if name.is_none() && !given_here(run, &n) => {
                eprintln!("nerka: warning: {e} (left out)");
                continue;
            }
            Err(e) => anyhow::bail!(e),
        };
        if let Some(note) = &r.signal_note {
            eprintln!("check '{}': {note}", r.name);
        }
        back |= r.times_go_back;
        for s in &r.scopes {
            let shown = match &s.verdict {
                Verdict::Ok => "ok".to_owned(),
                Verdict::Issue(n) => format!("{n}x"),
                Verdict::Fact(Some(v)) => v.clone(),
                Verdict::Fact(None) => "-".into(),
            };
            if matches!(s.verdict, Verdict::Issue(_)) {
                issues += 1;
            }
            if !json {
                writeln!(out, "{}\t{}\t{}\t{shown}", r.name, r.kind.as_str(), s.scope.label)?;
                for e in s.evidence.iter().take(evidence) {
                    let lines: Vec<String> = e.rows.iter().map(|&r| at(r)).collect();
                    let text = f.line_text(e.rows[0]).unwrap_or_default();
                    let note = if e.note.is_empty() { String::new() } else { format!(" ({})", e.note) };
                    writeln!(out, "\t\t\t{}{note}: {text}", lines.join(" -> "))?;
                }
            }
        }
        if json {
            // Built in core, as the MCP `checks` tool answers.
            let place = |row: LineNo| v.place(row);
            rows.extend(nerka_core::agent::check_rows(&r, evidence.max(1), &place).iter().map(|v| format!("  {v}")));
        }
    }
    if back {
        eprintln!(
            "nerka: warning: time goes backward in this view: rate, gap and then / missing expect lines in time \
             order, so their results may be wrong{}",
            if run.merge { "" } else { " (--merge puts several files in time order)" }
        );
    }
    if !json {
        out.flush()?;
        eprintln!("checks: {took:.2?}");
    }
    if json {
        writeln!(out, "{{\"results\": [\n{}\n ]}}", rows.join(",\n"))?;
    }
    Ok(issues)
}

/// `nerka compare`: two files, or one with a filter per set.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compare(
    run: &Run,
    files: &[PathBuf],
    filters: [Option<String>; 2],
    within: Option<String>,
    options: PatternOptions,
    listed: &pattern::Listed,
    top: usize,
    queries: bool,
    json: bool,
    stats: bool,
    out: &mut impl Write,
) -> Result<()> {
    let min_score = listed.min_score;
    if files.len() == 1 && filters.iter().any(Option::is_none) {
        anyhow::bail!("one file: give a filter per set (--a FILTER --b FILTER), or two files");
    }
    let views: Vec<Opened> = files.iter().map(|f| open(run, std::slice::from_ref(f))).collect::<Result<_>>()?;
    let view = |side: usize| &views[side.min(views.len() - 1)];
    // A side's lines: its filter and --in, both.
    let mut lines: [Option<Vec<LineNo>>; 2] = [None, None];
    for (side, filter) in filters.iter().enumerate() {
        let q = match (filter, &within) {
            (Some(f), Some(w)) => Some(format!("({w}) AND ({f})")),
            (Some(f), None) => Some(f.clone()),
            (None, w) => w.clone(),
        };
        if let Some(q) = q {
            let v = view(side);
            let f = &*v.source;
            lines[side] =
                Some(search(f, &with_marks(Filter::Query(compile(run, &q, v)?), v)?, &Progress::new())?.lines);
        }
    }
    let set = |side: usize| pattern::Set { source: &*view(side).source, lines: lines[side].as_deref() };
    let t = Instant::now();
    let ps = pattern::compare(set(0), set(1), &options, &Progress::new())?;
    let diffs = pattern::differences(&ps, listed);
    let took = t.elapsed();
    let name = |side: usize| {
        let v = view(side);
        let file = v.paths.first().map(|p| p.display().to_string()).unwrap_or_default();
        match &filters[side] {
            Some(f) => format!("{file} where {f}"),
            None => file,
        }
    };
    let shown = if top == 0 { diffs.len() } else { top.min(diffs.len()) };
    if json {
        let names = [views[0].names(), view(1).names()];
        let av = agent::View { source: &*view(0).source, files: &names[0], compact: false, width: 0, matches: None };
        let bv = agent::View { source: &*view(1).source, files: &names[1], compact: false, width: 0, matches: None };
        let side = |k: usize| {
            Value::object([
                ("file", Value::from(view(k).paths.first().map(|p| p.display().to_string()))),
                ("filter", filters[k].clone().into()),
                ("lines", ps.lines[k].into()),
            ])
        };
        let v = agent::compare(&ps, &diffs, [&av, &bv], [side(0), side(1)], listed, top, queries);
        writeln!(out, "{v}")?;
        if stats {
            out.flush()?;
            eprintln!(
                "{} patterns, {} differences | grouped and compared in {took:.2?}",
                ps.patterns.len(),
                diffs.len()
            );
        }
        return Ok(());
    }
    writeln!(out, "A: {} ({} lines)", name(0), ps.lines[0])?;
    writeln!(out, "B: {} ({} lines)", name(1), ps.lines[1])?;
    let mut section = None;
    for d in &diffs[..shown] {
        if section != Some(d.change) {
            section = Some(d.change);
            let title = match d.change {
                pattern::Change::New => "New in B".to_owned(),
                pattern::Change::Gone => "Gone from B".to_owned(),
                pattern::Change::Changed => format!("Changed (score {min_score} or more)"),
                pattern::Change::Same => format!("Same in both (score below {min_score})"),
            };
            writeln!(
                out,
                "
{title}
{:>9} {:>8} {:>8} {:>7}  {:<9} pattern",
                "score", "A", "B", "change", "first"
            )?;
        }
        let p = &ps.patterns[d.pattern];
        let change = match d.counts {
            [0, _] => "new".to_owned(),
            [_, 0] => "gone".to_owned(),
            _ => format!("×{:.2}", d.ratio()),
        };
        let side = agent::compare_side(d);
        let (sides, what) = match d.value {
            None => (&p.sides, p.template()),
            Some((s, v)) => {
                let value = &p.slots().nth(s).expect("a slot").values[v];
                (&value.sides, format!("{}  → slot {}: {}", p.template(), s + 1, value.value()))
            }
        };
        let first = format!("{}:{}", ["A", "B"][side], sides[side].first + 1);
        let fields: String = p.fields.iter().map(|(n, v)| format!("{n}={v} ")).collect();
        writeln!(out, "{:>9.1} {:>8} {:>8} {change:>7}  {first:<9} {fields}{what}", d.score, d.counts[0], d.counts[1])?;
        if queries {
            writeln!(out, "{:47}{}", "", ps.query(p))?;
        }
    }
    if shown < diffs.len() {
        writeln!(out, "… {} more (-n 0: all)", diffs.len() - shown)?;
    }
    if diffs.is_empty() {
        if listed.changes == pattern::Listed::default().changes && listed.rows == pattern::Rows::All {
            writeln!(out, "nothing new or gone, and no change scoring {min_score} or more")?;
        } else {
            let (show, rows) = (listed.changes_text(), listed.rows.name());
            writeln!(out, "nothing listed (--show {show}, --rows {rows}, --min-score {min_score})")?;
        }
    }
    if stats {
        out.flush()?;
        eprintln!("{} patterns, {} differences | grouped and compared in {took:.2?}", ps.patterns.len(), diffs.len());
        eprintln!("{}", engine_stats(&ps.stats));
    }
    Ok(())
}

/// `nerka export`: the bundle to `output` or stdout, what is in it to stderr.
pub(crate) fn export(output: Option<&Path>, only: &[String], out: &mut impl Write) -> Result<()> {
    let mut picks: Vec<(Kind, Option<&str>)> = Vec::new();
    for o in only {
        let (k, name) = o.split_once(':').map_or((o.as_str(), None), |(k, n)| (k, Some(n)));
        let kind = Kind::parse(k)
            .with_context(|| format!("--only {o}: '{k}' isn't pack, preset, plot, check, signal or profile"))?;
        picks.push((kind, name));
    }
    let takes =
        |(k, n): &(Kind, Option<&str>), i: &Item| *k == i.kind && n.is_none_or(|n| n.eq_ignore_ascii_case(&i.name));
    let (bundle, errors) = store()?.export(&|i| picks.is_empty() || picks.iter().any(|p| takes(p, i)));
    for e in &errors {
        eprintln!("nerka: not exported: {e}");
    }
    for p in &picks {
        if p.1.is_some() && !bundle.items.iter().any(|i| takes(p, i)) {
            anyhow::bail!("--only {}:{}: no such {} in the config folder", p.0, p.1.unwrap_or_default(), p.0);
        }
    }
    let text = bundle.to_text();
    match output {
        Some(path) => nerka_core::write_atomic(path, &text).with_context(|| format!("writing {}", path.display()))?,
        None => out.write_all(text.as_bytes())?,
    }
    let counts: Vec<String> = Kind::ALL
        .iter()
        .filter_map(|&k| {
            let n = bundle.items.iter().filter(|i| i.kind == k).count();
            (n > 0).then(|| format!("{n} {}", if n == 1 { k.as_str() } else { k.plural() }))
        })
        .collect();
    eprintln!("nerka: exported {}", if counts.is_empty() { "nothing".to_owned() } else { counts.join(", ") });
    Ok(())
}

/// `nerka import`: the plan, a line per item, then what was done.
pub(crate) fn import(file: &Path, dry_run: bool, conflicts: Conflicts, out: &mut impl Write) -> Result<()> {
    let text = if file == Path::new("-") {
        std::io::read_to_string(std::io::stdin())?
    } else {
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?
    };
    let bundle = Bundle::parse(&file.display().to_string(), &text)?;
    let store = store()?;
    let mut plan = store.plan(&bundle);
    plan.set_conflicts(match conflicts {
        Conflicts::Both => Choice::Both,
        Conflicts::Theirs => Choice::Take,
        Conflicts::Mine => Choice::Skip,
    });
    for p in &plan.items {
        match &p.status {
            Status::Invalid(why) => writeln!(out, "{:<9}  {} {}: {why}", p.status_text(), p.kind, p.name)?,
            _ => writeln!(out, "{:<9}  {} {}: {}", p.status_text(), p.kind, p.name, p.choice_text(p.choice))?,
        }
    }
    for n in &plan.notes {
        writeln!(out, "note: {n}")?;
    }
    if dry_run {
        writeln!(
            out,
            "dry run: {} item{} would be written",
            plan.changes(),
            if plan.changes() == 1 { "" } else { "s" }
        )?;
    } else {
        let done = store.apply(&plan);
        writeln!(out, "imported: {}", done.summary())?;
        if !done.errors.is_empty() {
            out.flush()?;
            anyhow::bail!("{} item(s) not written", done.errors.len());
        }
    }
    if plan.invalid() > 0 {
        out.flush()?;
        return Err(status1(format!("{} invalid item(s) not imported", plan.invalid())));
    }
    Ok(())
}

/// The per-user config folder.
pub(crate) fn store() -> Result<Store> {
    Store::user().context("no per-user config folder (APPDATA, XDG_CONFIG_HOME or HOME isn't set)")
}

/// `marks` shows a bookmark's line at most this many characters (cut with
/// `…`; the evaluation: each bookmark printed kilobytes of hex).
pub(crate) const MARK_WIDTH: usize = 200;

pub(crate) fn cmd_open(run: &Run, files: Vec<PathBuf>, out: &mut impl Write) -> Result<()> {
    let view = open_silent(run, &files)?;
    let (f, took) = (&*view.source, view.took);
    let info = f.info();
    if view.paths.len() > 1 {
        let names: Vec<String> = view.paths.iter().map(|p| p.display().to_string()).collect();
        writeln!(out, "files:       {}", names.join(", "))?;
    } else {
        writeln!(out, "file:        {}", f.name())?;
    }
    writeln!(out, "read as:     {}", f.format())?;
    writeln!(out, "size:        {} bytes", f.size_bytes())?;
    writeln!(out, "lines:       {}", f.line_count())?;
    if !info.protocols.is_empty() {
        writeln!(out, "protocols:   {}", info.protocols.join(", "))?;
    }
    if !f.schema().is_empty() {
        let names: Vec<&str> = f.schema().iter().map(|d| d.name.as_ref()).collect();
        writeln!(out, "fields:      {}", names.join(", "))?;
    }
    writeln!(out, "index mem:   {} KiB", f.index_memory_bytes() / 1024)?;
    writeln!(out, "index time:  {took:.2?} ({:.0} MiB/s)", mib_per_s(f.size_bytes(), took))?;
    // How each text file was read, and each file's time.
    for r in &info.reading {
        let file = if r.file.is_empty() { String::new() } else { format!("{}: ", r.file) };
        let profile = if r.profile.is_empty() { String::new() } else { format!("profile {} ({}), ", r.profile, r.why) };
        let moved = if r.offset == 0.0 {
            String::new()
        } else {
            format!(", moved {}", nerka_core::time::format_offset(r.offset))
        };
        writeln!(out, "time:        {file}{profile}{}{moved}", r.time)?;
    }
    for n in &info.notes {
        writeln!(out, "note:        {n}")?;
    }
    for h in agent::hints(f) {
        writeln!(out, "hint:        {h}")?;
    }
    // The signals, lifecycles and checks a command here would use.
    let agents: Vec<String> = agent_signals(run, &view).iter().map(|d| d.name().to_owned()).collect();
    let d = agent::defined(&signals_for(run, &view), &run_checks(run, false)?, &run.given, &agents);
    for (key, label, at) in [("signals", "signals:", "@"), ("lifecycles", "lifecycles:", ""), ("checks", "checks:", "")]
    {
        let items: Vec<String> = (d.get(key).and_then(|v| v.as_array()).unwrap_or_default().iter())
            .map(|i| {
                let text = |k: &str| i.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_owned();
                let off = if i.get("on").and_then(|v| v.as_bool()) == Some(false) { ", off" } else { "" };
                format!("{at}{} ({}{off})", text("name"), text("from"))
            })
            .collect();
        if !items.is_empty() {
            writeln!(out, "{label:<12} {}", items.join(", "))?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_search(
    run: &Run,
    packs: &[PathBuf],
    args: Vec<String>,
    within: Option<String>,
    picks: PickArgs,
    ignore_case: bool,
    fixed: bool,
    invert: bool,
    o: OutputArgs,
    mut out: &mut impl Write,
) -> Result<bool> {
    let found;
    let options = MatcherOptions { case_insensitive: ignore_case, fixed_string: fixed, invert };
    // PATTERN FILE…, or FILE… with pack picks.
    let pattern = if picks.is_empty() { args.first().cloned() } else { None };
    let files: Vec<PathBuf> = args.iter().skip(usize::from(pattern.is_some())).map(PathBuf::from).collect();
    if !picks.is_empty() && !files.is_empty() && !files[0].exists() {
        anyhow::bail!("give either a PATTERN or pack picks (--pick, -l, -x, -X), not both");
    }
    if files.is_empty() {
        anyhow::bail!("missing FILE (search PATTERN FILE…, or search FILE… with pack picks)");
    }
    match (pattern, picks.is_empty()) {
        (None, true) => anyhow::bail!("missing PATTERN (or pack picks: -q, -l, -x, -X)"),
        (Some(_), false) => unreachable!("a pattern is read only without picks"),
        (Some(pattern), true) => {
            let m = Matcher::new(&pattern, options)?;
            match within {
                None => found = run_filter(run, &files, |_| Ok(Filter::Regex(m)), &o, &mut out)? > 0,
                Some(w) => {
                    let set = SearchSet { include: vec![Filter::Regex(m)], exclude: vec![] };
                    found = run_search_within(run, &files, Some(&w), set, &[], &o, &mut out)? > 0;
                }
            }
        }
        (None, false) => {
            if ignore_case || fixed || invert {
                anyhow::bail!("-i, -F and -v apply to a PATTERN, not to pack picks");
            }
            let lib = library(run, packs)?;
            let e = expand(&picks, &lib)?;
            *run.picked.borrow_mut() = crate::open::picked(&e, &lib);
            let names: Vec<String> = e.parts_with(Role::Include).map(|p| p.query.clone()).collect();
            found = run_search_within(run, &files, within.as_deref(), e.search_set()?, &names, &o, &mut out)? > 0;
        }
    }
    Ok(found)
}

pub(crate) fn cmd_filter(
    run: &Run,
    query: String,
    files: Vec<PathBuf>,
    before: Option<String>,
    after: Option<String>,
    o: OutputArgs,
    mut out: &mut impl Write,
) -> Result<bool> {
    let found = if before.is_none() && after.is_none() {
        run_filter(run, &files, |view| Ok(Filter::Query(compile(run, &query, view)?)), &o, &mut out)? > 0
    } else {
        let dur = |d: &Option<String>, what: &str| -> Result<String> {
            match d {
                None => Ok("0s".into()),
                Some(t) if nerka_core::lifecycle::parse_duration(t).is_some() => Ok(t.trim().to_owned()),
                Some(t) => Err(anyhow::anyhow!("--{what}: '{t}' isn't a duration (30s, 500ms, 2m)")),
            }
        };
        let (b, a) = (dur(&before, "before")?, dur(&after, "after")?);
        run_window(run, &files, &query, &b, &a, &o, &mut out)? > 0
    };
    Ok(found)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_patterns(
    run: &Run,
    files: Vec<PathBuf>,
    within: Option<String>,
    engine: PatternArgs,
    top: usize,
    rare: bool,
    values: bool,
    queries: bool,
    show: Option<usize>,
    json: bool,
    stats: bool,
    out: &mut impl Write,
) -> Result<()> {
    let options = engine.options(run, show.is_some())?;
    let view = open(run, &files)?;
    let f = &*view.source;
    let lines = match &within {
        Some(w) => {
            Some(search(f, &with_marks(Filter::Query(compile(run, w, &view)?), &view)?, &Progress::new())?.lines)
        }
        None => None,
    };
    let t = Instant::now();
    let mut ps = nerka_core::pattern::detect(f, lines.as_deref(), &options, &Progress::new())?;
    let took = t.elapsed();
    if rare {
        ps.patterns.sort_by(|a, b| a.count().cmp(&b.count()).then(a.first().cmp(&b.first())));
    }
    let at = locator(f);
    let shown = if top == 0 { ps.patterns.len() } else { top.min(ps.patterns.len()) };
    if json {
        let names = view.names();
        let v = agent::View { source: f, files: &names, compact: false, width: 0, matches: None };
        let detail = agent::PatternDetail { values, queries, lines: show };
        writeln!(out, "{}", agent::patterns(&ps, &v, top, detail))?;
    }
    let place = |l: LineNo| {
        if view.paths.len() > 1 {
            let (k, l) = at(l);
            format!("{}:{}", view.paths[k].display(), l + 1)
        } else {
            (l + 1).to_string()
        }
    };
    for p in ps.patterns[..shown].iter().filter(|_| !json) {
        let first = place(p.first());
        let share = 100.0 * p.count() as f64 / ps.total().max(1) as f64;
        write!(out, "{:>9} {share:>5.1}%  {first:>7}  ", p.count())?;
        for (name, value) in &p.fields {
            write!(out, "{name}={value} ")?;
        }
        let unsorted = if p.unsorted { "  (not sorted: too many kinds of lines)" } else { "" };
        writeln!(out, "{}{unsorted}", p.template())?;
        if values {
            for (k, s) in p.slots().enumerate() {
                let kind = if s.is_state() { "state" } else { "values" };
                let more = if s.overflow { ", more not kept" } else { "" };
                writeln!(out, "{:28}slot {} ({kind}{more}):", "", k + 1)?;
                for v in &s.values {
                    let lines = if v.first() == v.last() {
                        place(v.first())
                    } else {
                        format!("{}–{}", place(v.first()), place(v.last()))
                    };
                    writeln!(out, "{:30}{:>9}  {:<24} {lines}", "", v.count(), v.value())?;
                }
            }
        }
        if queries {
            writeln!(out, "{:28}{}", "", ps.query(p))?;
        }
        if let Some(n) = show {
            let n = if n == 0 { usize::MAX } else { n };
            for &l in p.lines[0].iter().take(n) {
                let text = f.line_text(l).unwrap_or_default();
                writeln!(out, "{:28}{:>9}: {text}", "", place(l))?;
            }
            if p.lines[0].len() > n {
                writeln!(out, "{:28}… {} more lines", "", p.lines[0].len() - n)?;
            }
        }
    }
    if shown < ps.patterns.len() && !json {
        writeln!(out, "… {} more (-n 0: all)", ps.patterns.len() - shown)?;
    }
    if stats {
        out.flush()?;
        eprintln!(
            "{} patterns in {} lines | index {:.2?} | patterns {took:.2?}",
            ps.patterns.len(),
            ps.total(),
            view.took
        );
        eprintln!("{}", engine_stats(&ps.stats));
    }
    Ok(())
}

pub(crate) fn cmd_anonymize(
    run: &Run,
    files: Vec<PathBuf>,
    output: PathBuf,
    within: Option<String>,
    keep: Vec<String>,
    seed: Option<String>,
    ids: bool,
) -> Result<()> {
    let same = |p: &Path| {
        let c = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.to_owned());
        c(p) == c(&output)
    };
    if files.iter().any(|f| same(f)) {
        anyhow::bail!("{}: the output can't be one of the files read", output.display());
    }
    let view = open(run, &files)?;
    let f = &*view.source;
    let lines = match &within {
        Some(w) => {
            Some(search(f, &with_marks(Filter::Query(compile(run, w, &view)?), &view)?, &Progress::new())?.lines)
        }
        None => None,
    };
    let n = lines.as_ref().map_or(f.line_count(), |l| l.len() as u64);
    let file = std::fs::File::create(&output).with_context(|| format!("creating {}", output.display()))?;
    let mut w = BufWriter::new(file);
    let mut a = nerka_core::anonymize::Anonymizer::new(seed.as_deref(), keep);
    let what = nerka_core::anonymize::anonymize(f, lines.as_deref(), &mut a, ids, &mut w, &Progress::new())?;
    w.flush().with_context(|| format!("writing {}", output.display()))?;
    let what = match what {
        nerka_core::anonymize::Written::Dlt => "DLT",
        nerka_core::anonymize::Written::Text => "text",
    };
    let key = if seed.is_none() { "; keyed at random: the words can't be mapped back" } else { "" };
    eprintln!("nerka: {n} lines anonymized into {} ({what}){key}", output.display());
    Ok(())
}

pub(crate) fn cmd_expand(
    run: &Run,
    packs: &[PathBuf],
    picks: PickArgs,
    parts: bool,
    out: &mut impl Write,
) -> Result<()> {
    if picks.is_empty() {
        anyhow::bail!("nothing picked: use --pick ID, -l LABEL, --require ID, -R LABEL, -x ID or -X LABEL");
    }
    let e = expand(&picks, &library(run, packs)?)?;
    writeln!(out, "{}", e.nfd)?;
    if parts {
        for p in &e.parts {
            let role = match p.role {
                Role::Include => "include",
                Role::Require => "require",
                Role::Exclude => "exclude",
                Role::Signal => "signal",
            };
            let note = p.covered.as_ref().map(|by| format!(" (in {by}, not repeated)")).unwrap_or_default();
            // An instance: its own arguments.
            let args = if p.args.is_empty() {
                String::new()
            } else {
                let a: Vec<String> = p.args.iter().map(|(k, v)| format!("{k}={}", v.value)).collect();
                format!("({})", a.join(", "))
            };
            writeln!(out, "{role} {}{args}{note}: {}", p.query, e.part_nfd(p))?;
        }
    }
    Ok(())
}

pub(crate) fn cmd_packs(run: &Run, packs: &[PathBuf], out: &mut impl Write) -> Result<()> {
    for p in library(run, packs)?.packs() {
        writeln!(out, "{}  ({})", p.name, p.file)?;
        for q in &p.queries {
            let mut line = format!("  {}.{}", p.name, q.id);
            if !q.params.is_empty() {
                line += &format!("({})", q.params.join(", "));
            }
            if let Some(parent) = p.parent_of(q) {
                line += &format!("  parent: {parent}");
            }
            if !q.labels.is_empty() {
                line += &format!("  labels: {}", q.labels.join(", "));
            }
            writeln!(out, "{line}")?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_marks(
    run: &Run,
    file: PathBuf,
    json: bool,
    add: Option<u64>,
    note: Option<String>,
    name: Option<String>,
    by: Option<String>,
    remove: Option<u64>,
    out: &mut impl Write,
) -> Result<()> {
    if file == Path::new("-") {
        anyhow::bail!("bookmarks are kept next to a file, not for stdin");
    }
    let f = open(run, std::slice::from_ref(&file))?.source;
    let mut marks = Bookmarks::load_for(&file, &*f)?;
    // A line of the file: in records, the record holding it.
    let row = |line: u64, what: &str| -> Result<LineNo> {
        if line == 0 {
            anyhow::bail!("--{what} 0: lines count from 1");
        }
        agent::row_of_file_line(&*f, 0, line - 1).map_err(|e| anyhow::anyhow!("--{what} {line}: {e}"))
    };
    let file_line = |row: LineNo| agent::locator(&*f)(row).1 + 1;
    let shown: Vec<LineNo> = match (add, remove) {
        (Some(line), _) => {
            let l = row(line, "add")?;
            // The user's own bookmark stays as it is: an agent's
            // text would read as theirs (review 2026-11-29, R1).
            if marks.contains(l) && marks.author(l).is_none() && by.as_deref() != Some("") {
                let name = marks.name(l).unwrap_or_default();
                anyhow::bail!(
                    "--add {line}: the line has the user's bookmark {name}, left as it is \
                     (--by '' changes it as the user)"
                );
            }
            if !marks.contains(l) {
                marks.toggle(l);
                marks.set_author(l, by.as_deref().unwrap_or("ai"));
            } else if let Some(by) = &by {
                marks.set_author(l, by);
            }
            if let Some(n) = note {
                marks.set_note(l, n);
            }
            if let Some(n) = name {
                if marks.iter_named().any(|(o, x, _)| o != l && x.eq_ignore_ascii_case(n.trim())) {
                    anyhow::bail!("--name {n}: another bookmark is called so");
                }
                marks.set_name(l, n);
            }
            marks.save_for(&file, &*f).context("saving the bookmarks")?;
            vec![l]
        }
        (None, Some(line)) => {
            let l = row(line, "remove")?;
            if !marks.remove(l) {
                anyhow::bail!("--remove {line}: no bookmark on that line");
            }
            marks.save_for(&file, &*f).context("saving the bookmarks")?;
            Vec::new()
        }
        (None, None) => marks.iter_named().map(|(l, _, _)| l).collect(),
    };
    for l in shown {
        let (name, note) = (marks.name(l).unwrap_or_default(), marks.note(l).unwrap_or_default());
        let text = f.line_text(l).unwrap_or_default();
        if json {
            let mut place = Value::new_object();
            place.push("file", file.display().to_string()).push("line", file_line(l));
            let mut v = agent::bookmark(place, &marks, l);
            v.push("raw", text.into_owned());
            agent::cut_raw(&mut v, MARK_WIDTH);
            writeln!(out, "{v}")?;
            continue;
        }
        // The line for orientation: a payload of hex is cut short.
        let text: String = if text.chars().count() > MARK_WIDTH {
            text.chars().take(MARK_WIDTH).chain(std::iter::once('…')).collect()
        } else {
            text.into_owned()
        };
        // Its anchor didn't find its line: it may be elsewhere.
        let unsure = if marks.is_unsure(l) { "?" } else { "" };
        let by = marks.author(l).map(|a| format!(" ({a})")).unwrap_or_default();
        let name = format!("{name}{unsure}{by}");
        if note.is_empty() {
            writeln!(out, "{name} {}: {text}", file_line(l))?;
        } else {
            writeln!(out, "{name} {}: {text}\n    # {note}", file_line(l))?;
        }
    }
    Ok(())
}

pub(crate) fn cmd_lines(
    run: &Run,
    file: PathBuf,
    from: u64,
    to: u64,
    no_line_numbers: bool,
    json: JsonArgs,
    out: &mut impl Write,
) -> Result<()> {
    if from > to {
        anyhow::bail!("lines {from} to {to}: the first line is after the last");
    }
    // The file's own lines, whatever --records says: a record's
    // lines are read by their numbers in the file.
    let f = open_as(run, std::slice::from_ref(&file), true)?.source;
    let fields = agent::Fields::parse(&json.fields, &*f).map_err(|e| anyhow::anyhow!("--fields: {e}"))?;
    let name = file.display().to_string();
    let last = to.min(f.line_count());
    for l in from.max(1)..=last {
        if json.json {
            let mut v = agent::line(&*f, l - 1, &name, l - 1, &fields);
            agent::cut_raw(&mut v, json.width);
            writeln!(out, "{v}")?;
        } else {
            // Numbered as filter numbers them (owner, 2026-11-25).
            if !no_line_numbers {
                write!(out, "{l}:")?;
            }
            out.write_all(&f.line_bytes(l - 1).unwrap_or_default())?;
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}
