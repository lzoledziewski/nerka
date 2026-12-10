//! `nerka summary`: a file's lifecycles run by run and its checks' results
//! in one report (`nerka_core::agent::report`), with a preset's lines.

use super::*;

/// `nerka summary`: the view, its lifecycles and its checks' results in
/// one report (built in core, `agent::report`); with `preset`, how many
/// lines its filter keeps, overall and per run. Returns how many results
/// are issues.
pub(crate) fn summary(
    run: &Run,
    files: &[PathBuf],
    preset: Option<&str>,
    json: bool,
    evidence: usize,
    packs: &[PathBuf],
    out: &mut impl Write,
) -> Result<usize> {
    use nerka_core::time::format_time;
    let view = open(run, files)?;
    let f = &*view.source;
    let names: Vec<String> = view.paths.iter().map(|p| p.display().to_string()).collect();
    let mut signals = signals_for(run, &view);
    let progress = Progress::new();
    let mut lib: Option<Library> = None;
    // The preset: its filter, its queries' signals (as a tab has them), and
    // the checks and lifecycles it names.
    let mut kept: Option<(String, String, Vec<LineNo>)> = None;
    let mut check_refs: Option<(String, Vec<String>)> = None;
    if let Some(name) = preset {
        let dir = nerka_core::preset::default_dir().filter(|_| run.saved);
        let p = nerka_core::preset::find(name, dir.as_deref()).map_err(anyhow::Error::msg)?;
        let base = library(run, packs)?;
        if let Some(want) = &p.lifecycles {
            pick_lifecycles(run, &mut signals, &p.name, want, &base);
        }
        if let Some(want) = &p.signals {
            pick_signals(run, &mut signals, &p.name, want);
        }
        check_refs = p.checks.clone().map(|c| (p.name.clone(), c));
        let sel = p.selected(&base).map_err(anyhow::Error::msg)?;
        if !sel.missing.is_empty() {
            eprintln!("nerka: warning: preset '{}': not loaded: {} (left out)", p.name, sel.missing.join(", "));
        }
        // A preset of typed boxes only selects no query.
        let picked = sel.selection != Selection::default();
        let exp = if picked { Some(pack::expand_values(&sel.selection, &sel.library, &sel.values)?) } else { None };
        if let Some(exp) = &exp {
            let pins: Vec<Vec<(String, nerka_core::SignalOptions)>> = (exp.parts.iter())
                .map(|part| sel.library.get(&part.query).map(|(_, q)| q.signals.clone()).unwrap_or_default())
                .collect();
            let parts: Vec<nerka_core::QueryPart<'_>> = (exp.parts.iter().enumerate())
                .filter(|(_, part)| part.role != Role::Exclude)
                .map(|(i, part)| nerka_core::QueryPart { name: &part.query, nfd: exp.part_nfd(part), pins: &pins[i] })
                .collect();
            for d in nerka_core::query_signals(&parts, f, &|_| None) {
                if signals.get(d.name()).is_none() {
                    signals.set(d);
                }
            }
        }
        let nfd = exp.as_ref().map(|e| e.nfd.clone()).unwrap_or_default();
        let filter = match &p.filter {
            Some(nerka_core::preset::BoxText::Typed { tag, text }) => Some((
                text.clone(),
                nerka_core::preset::box_filter(tag, text, f.schema(), &signals).map_err(anyhow::Error::msg)?,
            )),
            _ if nfd.trim().is_empty() => None,
            _ => Some((nfd.clone(), Filter::Query(compile(run, &nfd, &view)?))),
        };
        let (text, rows) = match filter {
            Some((text, filter)) => (text, search(f, &filter, &progress)?.lines),
            None => ("(none: every line)".to_owned(), (0..f.line_count()).collect()),
        };
        kept = Some((p.name.clone(), text, rows));
        lib = Some(sel.library);
    }
    // Every lifecycle defined, and every check that is on.
    let mut lifecycles = Vec::new();
    for def in signals.lifecycles() {
        match def.lifecycles(f, &progress) {
            Ok(l) => lifecycles.push((def.name().to_owned(), l)),
            Err(e) => eprintln!("nerka: warning: lifecycle '{}': {e} (left out)", def.name()),
        }
    }
    let mut checks = run_checks(run, true)?;
    // The preset's: those it names on, the others off (a --check stays).
    if let Some((preset, want)) = &check_refs {
        let given = &run.given;
        for n in want.iter().filter(|n| checks.get(n).is_none()) {
            eprintln!("nerka: warning: preset '{preset}': no saved check '{n}' (left out)");
        }
        checks = checks.switched(|c| named(c.name(), want) || named(c.name(), given));
    }
    let results = if checks.iter().any(|c| c.is_on()) {
        let lib = match lib {
            Some(l) => l,
            None if checks.iter().any(|d| !d.unresolved().is_empty()) => library(run, packs)?,
            None => Library::new(),
        };
        checks.run_all(f, &signals, &lib, &progress)?.results
    } else {
        Vec::new()
    };
    let issues = agent::issue_count(&results);
    // One file: its lines are `{"line"}`, its path said once (`files`).
    let v = agent::View { source: f, files: &names, compact: names.len() == 1, width: 0, matches: None };
    let preset_ref = kept.as_ref().map(|(n, t, rows)| (n.as_str(), t.as_str(), rows.as_slice()));
    let report = agent::Report { view: &v, preset: preset_ref, lifecycles: &lifecycles, checks: &results, evidence };
    if json {
        writeln!(out, "{}", agent::report(&report, &progress)?)?;
        return Ok(issues);
    }
    // Text: the same report, for a person.
    let r = agent::report(&report, &progress)?;
    let num = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
    let time = |t: Option<f64>| t.map(|t| format_time(t, 3)).unwrap_or_else(|| "-".into());
    let place = |row: LineNo| {
        let (file, line) = agent::locator(f)(row);
        if names.len() > 1 { format!("{}:{}", names[file], line + 1) } else { format!("line {}", line + 1) }
    };
    let total = f.line_count();
    writeln!(out, "file:        {} ({}), {total} lines", names.join(", "), f.format())?;
    if let Some((a, b)) = agent::time_span(f) {
        let zone = if nerka_core::time::is_local() { "local time" } else { "UTC" };
        writeln!(out, "time:        {} - {} ({:.1} s, {zone})", time(Some(a)), time(Some(b)), b - a)?;
    }
    if let Some(levels) = r.get("levels") {
        let shown: Vec<String> = ["FATAL", "ERROR", "WARN", "NOTICE", "INFO", "DEBUG", "TRACE", "none"]
            .iter()
            .filter_map(|l| Some((l, num(levels.get(l)))).filter(|(_, n)| *n > 0))
            .map(|(l, n)| format!("{} {n}", l.to_lowercase()))
            .collect();
        if !shown.is_empty() {
            writeln!(out, "levels:      {}", shown.join(", "))?;
        }
    }
    if let Some((name, text, rows)) = &kept {
        let pct = if total == 0 { 0.0 } else { rows.len() as f64 * 100.0 / total as f64 };
        writeln!(out, "preset:      {name}: {} lines ({pct:.1} %), filter {text}", rows.len())?;
    }
    if lifecycles.is_empty() {
        writeln!(out, "lifecycles:  none defined (nerka-gui's Signals panel, or --lifecycle)")?;
    }
    for (li, (name, l)) in lifecycles.iter().enumerate() {
        writeln!(out, "lifecycles:  {name}: {}", l.summary())?;
        let runs = r.get("lifecycles").and_then(|v| v.as_array()).and_then(|a| a.get(li)).and_then(|v| v.get("runs"));
        for (i, x) in l.lives.iter().enumerate() {
            let run = runs.and_then(|v| v.as_array()).and_then(|a| a.get(i));
            let preset = run.and_then(|v| v.get("preset_lines")).map(|n| format!(", preset {}", num(Some(n))));
            let issues: Vec<String> = (run
                .and_then(|v| v.get("issues"))
                .and_then(|v| v.as_array())
                .unwrap_or_default())
            .iter()
            .map(|i| format!("{} {}x", i.get("check").and_then(|c| c.as_str()).unwrap_or(""), num(i.get("count"))))
            .collect();
            let issues = if issues.is_empty() { String::new() } else { format!(", issues: {}", issues.join(", ")) };
            let dur = x.duration().map(|d| format!("{d:.1} s")).unwrap_or_else(|| "-".into());
            writeln!(
                out,
                "  {name} #{:<3} {:<12} {} - {}  {dur:>9}  {:<9} {} lines{}{issues}",
                x.number,
                place(x.first),
                time(x.first_time),
                time(x.last_time),
                x.outcome.as_str(),
                x.lines,
                preset.unwrap_or_default()
            )?;
        }
        for fi in &l.findings {
            writeln!(out, "  finding: {} at {}: {}", fi.kind.as_str(), place(fi.row), fi.detail)?;
        }
    }
    let ran = results.iter().filter(|(_, c)| c.is_ok()).count();
    if checks.is_empty() {
        writeln!(out, "checks:      none defined (nerka-gui's Checks, or --check)")?;
    } else if results.is_empty() {
        writeln!(out, "checks:      every check is off (name one: nerka check -n NAME)")?;
    } else {
        let with: usize = results
            .iter()
            .filter(|(_, c)| {
                c.as_ref()
                    .is_ok_and(|c| c.scopes.iter().any(|s| matches!(s.verdict, nerka_core::check::Verdict::Issue(_))))
            })
            .count();
        writeln!(out, "checks:      {ran} run, {with} with issues")?;
    }
    for (name, c) in &results {
        let c = match c {
            Ok(c) => c,
            Err(e) => {
                writeln!(out, "  {name}: error: {e}")?;
                continue;
            }
        };
        use nerka_core::check::Verdict;
        for (i, s) in c.scopes.iter().enumerate() {
            if i > 0 && s.verdict == Verdict::Ok {
                continue;
            }
            let shown = match &s.verdict {
                Verdict::Ok => "ok".to_owned(),
                Verdict::Issue(n) => format!("{n}x"),
                Verdict::Fact(Some(v)) => v.clone(),
                Verdict::Fact(None) => "-".into(),
            };
            writeln!(out, "  {:<16} {:<5} {:<10} {shown}", c.name, c.kind.as_str(), s.scope.label)?;
            for e in s.evidence.iter().take(evidence) {
                let text = f.line_text(e.rows[0]).unwrap_or_default();
                let note = if e.note.is_empty() { String::new() } else { format!(" ({})", e.note) };
                let at: Vec<String> = e.rows.iter().map(|&row| place(row)).collect();
                writeln!(out, "      {}{note}: {}", at.join(" -> "), text.trim_end())?;
            }
        }
        if c.times_go_back {
            writeln!(out, "      (time goes backward in this view: its result may be wrong)")?;
        }
    }
    writeln!(out, "issues:      {issues}")?;
    Ok(issues)
}

/// Whether `name` is one of `names` (case aside, as names are matched).
fn named(name: &str, names: &[String]) -> bool {
    names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// The saved signals (not lifecycles) a preset names are the ones in, a
/// saved one switched off too; the other saved ones are left out; a
/// `--signal`, the file's own and an agent's stay (owner, 2026-11-29). A
/// name no longer saved is said.
fn pick_signals(run: &Run, signals: &mut Signals, preset: &str, want: &[String]) {
    let given = &run.given;
    let saved = if run.saved { nerka_core::saved::signals().items } else { Signals::default() };
    let plain = || saved.iter().filter(|d| d.as_lifecycle().is_none());
    for n in want.iter().filter(|n| !plain().any(|d| d.name().eq_ignore_ascii_case(n)) && !named(n, given)) {
        eprintln!("nerka: warning: preset '{preset}': no saved signal '{n}' (left out)");
    }
    let out: Vec<String> = plain()
        .map(|d| d.name().to_owned())
        .filter(|n| signals.get(n).is_some() && !named(n, want) && !named(n, given))
        .collect();
    for n in out {
        signals.remove(&n);
    }
    let add: Vec<_> = plain()
        .filter(|d| named(d.name(), want) && signals.get(d.name()).is_none())
        .map(|d| (**d).clone().with_on(true))
        .collect();
    for d in add {
        signals.set(d);
    }
}

/// The lifecycles a preset names are the ones in (a saved one switched off
/// too, as a tab using the preset has them); the others are left out, a
/// `--lifecycle` stays. A name no longer saved is said.
fn pick_lifecycles(run: &Run, signals: &mut Signals, preset: &str, want: &[String], lib: &Library) {
    let given = &run.given;
    let saved = if run.saved { nerka_core::saved::signals().items } else { Signals::default() };
    for n in want.iter().filter(|n| !saved.lifecycles().any(|l| l.name().eq_ignore_ascii_case(n)) && !named(n, given)) {
        eprintln!("nerka: warning: preset '{preset}': no saved lifecycle '{n}' (left out)");
    }
    let out: Vec<String> =
        signals.lifecycles().map(|l| l.name().to_owned()).filter(|n| !named(n, want) && !named(n, given)).collect();
    for n in out {
        signals.remove(&n);
    }
    let add: Vec<_> = (saved.iter())
        .filter(|d| d.as_lifecycle().is_some() && named(d.name(), want) && signals.get(d.name()).is_none())
        .map(|d| (**d).clone().with_on(true))
        .collect();
    for d in add {
        signals.set(d);
    }
    if signals.lifecycles().any(|l| !l.unresolved().is_empty()) {
        signals.resolve_lifecycles(lib);
        let bad: Vec<String> =
            signals.lifecycles().filter(|l| !l.unresolved().is_empty()).map(|l| l.name().to_owned()).collect();
        for n in bad {
            eprintln!("nerka: warning: lifecycle '{n}': a library query it uses isn't loaded (left out)");
            signals.remove(&n);
        }
    }
}
