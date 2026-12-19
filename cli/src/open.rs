//! Opening the files a command reads.

use super::*;

/// Files opened as one view.
pub(crate) struct Opened {
    pub(crate) source: Box<dyn LogSource>,
    pub(crate) took: std::time::Duration,
    /// The files in the view's order (`--merge` orders them by their start).
    pub(crate) paths: Vec<PathBuf>,
}

/// [`open_silent`], and what the reader skipped or dropped on stderr
/// (review 2026-11-09, R3: counted, never said).
pub(crate) fn open(run: &Run, paths: &[PathBuf]) -> Result<Opened> {
    let view = open_silent(run, paths)?;
    for n in view.source.info().notes {
        eprintln!("nerka: note: {n}");
    }
    Ok(view)
}

impl Opened {
    /// Its files' names, for [`agent::View`].
    pub(crate) fn names(&self) -> Vec<String> {
        self.paths.iter().map(|p| p.display().to_string()).collect()
    }
}

/// One file, or several as one view (review 2026-11-09, R6: the console
/// opened one file): one after another in the order they start (files that
/// know their times; else as given), or merged by time with `--merge`;
/// files of kinds that don't go together are refused.
pub(crate) fn open_silent(run: &Run, paths: &[PathBuf]) -> Result<Opened> {
    open_as(run, paths, false)
}

/// `open_silent`, or with `lines` a line a row whatever `--records` says
/// (`nerka lines` reads the file's lines: owner, 2026-11-25).
pub(crate) fn open_as(run: &Run, paths: &[PathBuf], lines: bool) -> Result<Opened> {
    // Said plainly (it was "access denied" on Windows).
    if let Some(dir) = paths.iter().find(|p| p.is_dir()) {
        anyhow::bail!("{} is a folder: give a file", dir.display());
    }
    let t = Instant::now();
    let mut options = run.options.clone();
    if lines {
        options.records = Some(nerka_core::input::records::RecordSplit::Lines);
    }
    // `--offset`s by the files as given, or their names.
    for (file, ns) in &run.offsets {
        let name = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy() == file.as_str());
        match paths
            .iter()
            .find(|p| p.as_os_str().to_string_lossy() == file.as_str())
            .or_else(|| paths.iter().find(|p| name(p)))
        {
            Some(p) => options.offset_for.push((p.clone(), *ns)),
            None => anyhow::bail!("--offset {file}=…: no file given is {file}"),
        }
    }
    // What nerka-gui remembers for each file (Records…, Files): how it is
    // split, a profile forced on it, its offset; this command line's win.
    if run.saved {
        nerka_core::saved::add_remembered(&mut options, paths);
    }
    let options = &options;
    let progress = Progress::new();
    // `-`: text from stdin.
    if paths.iter().any(|p| p == Path::new("-")) {
        if paths.len() > 1 {
            anyhow::bail!("- (stdin) is read alone, not in a view with other files");
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).context("reading stdin")?;
        let source = nerka_core::open_text_bytes("-", bytes, options, &progress)?;
        return Ok(Opened { source, took: t.elapsed(), paths: paths.to_vec() });
    }
    // As nerka-gui opens them: files that know their times (DLT, captures,
    // text with a time) in the order they start, else as given.
    let (source, paths) =
        nerka_core::open_view(paths, options, run.merge, &progress).map_err(|e| anyhow::anyhow!("opening {e}"))?;
    Ok(Opened { source, took: t.elapsed(), paths })
}

/// The `--protocol` definitions, and the rules `--route`, `--protocol-port`
/// and `--disable-protocol` give (by protocol name: native or loaded).
pub(crate) fn capture_protocols(
    run: &Run,
    cli: &Cli,
    saved: &nerka_core::saved::Reading,
    capture: &mut nerka_core::input::capture::CaptureOptions,
) -> Result<()> {
    use nerka_core::input::capture::route::{Match, Route};
    use nerka_core::input::proto::{LoadedProtocol, ksy::KsyProtocol};
    // The definitions nerka-gui loaded; a --protocol of the same name
    // replaces one.
    if run.saved {
        let loaded = nerka_core::saved::protocols();
        warn_saved(&loaded.errors);
        capture.protocols = loaded.items;
    }
    let saved_count = capture.protocols.len();
    for f in &cli.protocol {
        let p = KsyProtocol::load(f)?;
        let p = LoadedProtocol::new(std::sync::Arc::new(p));
        let name = p.protocol.name().to_owned();
        match capture.protocols.iter().position(|o| o.protocol.name().eq_ignore_ascii_case(&name)) {
            Some(i) if i < saved_count => capture.protocols[i] = p,
            Some(_) => anyhow::bail!("{}: a protocol named {name} is loaded already", f.display()),
            None => capture.protocols.push(p),
        }
    }
    let known = |name: &str| {
        ["DLT", "SOMEIP", "syslog"].iter().any(|n| n.eq_ignore_ascii_case(name))
            || capture.protocols.iter().any(|p| p.protocol.name().eq_ignore_ascii_case(name))
    };
    let mut routes = Vec::new();
    for spec in &cli.protocol_port {
        let (name, port) =
            spec.split_once('=').ok_or_else(|| anyhow::anyhow!("--protocol-port {spec}: write NAME=PORT"))?;
        let port: u16 =
            port.trim().parse().map_err(|_| anyhow::anyhow!("--protocol-port {spec}: `{port}` isn't a port"))?;
        routes.push(Route { protocol: name.trim().to_owned(), rule: Match::port(port) });
    }
    for spec in &cli.route {
        routes.push(spec.parse::<Route>().map_err(|e| anyhow::anyhow!("--route {spec}: {e}"))?);
    }
    for r in &routes {
        if !known(&r.protocol) {
            anyhow::bail!("no protocol is named {} (DLT, SOMEIP, syslog or a --protocol's name)", r.protocol);
        }
        // A rule its protocol can't use: a TCP one for a protocol that
        // reads UDP only, an Ethernet one for a native protocol.
        nerka_core::input::capture::check_route(capture, r)
            .map_err(|e| anyhow::anyhow!("--route {}:{}: {e}", r.protocol, r.rule))?;
    }
    for name in &cli.disable_protocol {
        if !known(name) {
            anyhow::bail!("--disable-protocol {name}: no protocol is named so");
        }
    }
    // A protocol this command line gives rules to: its saved rules don't
    // count, and it is read even if saved as off.
    let given = |name: &str| routes.iter().any(|r| r.protocol.eq_ignore_ascii_case(name));
    let mut all: Vec<Route> =
        saved.routes.iter().filter(|r| known(&r.protocol) && !given(&r.protocol)).cloned().collect();
    let mut disabled: Vec<String> = saved.disabled.iter().filter(|n| !given(n)).cloned().collect();
    for n in &cli.disable_protocol {
        if !disabled.iter().any(|d| d.eq_ignore_ascii_case(n)) {
            disabled.push(n.clone());
        }
    }
    all.extend(routes);
    capture.routes = all;
    capture.disabled = disabled;
    // Said for the command line's definitions (a saved one is the window's).
    for p in &capture.protocols[saved_count..] {
        let name = p.protocol.name();
        if p.routes.is_empty() && !capture.routes.iter().any(|r| r.protocol.eq_ignore_ascii_case(name)) {
            eprintln!("nerka: protocol {name} matches no datagrams (--route {name}:PORT, or `match:` in its file)");
        }
    }
    Ok(())
}

/// The saved profiles with `--profile` definitions first; a `--profile
/// NAME` goes into `forced` (it must be one of them, or `default`).
pub(crate) fn profiles(
    saved: bool,
    given: &[String],
    forced: &mut Option<String>,
) -> Result<nerka_core::input::profile::Profiles> {
    use nerka_core::input::profile::{DEFAULT, Profile, Profiles};
    let (mut ps, errors) = if saved { Profiles::load_saved() } else { Default::default() };
    for e in errors {
        eprintln!("nerka: profiles: {e}");
    }
    // A definition with no `name` or `first` would never be chosen: given
    // here, it is meant for these files, so it is forced, as its NAME would be.
    let mut names: Vec<String> = Vec::new();
    for spec in given.iter().rev() {
        if spec.contains(':') {
            let p = Profile::parse_spec(spec).map_err(|e| {
                anyhow::anyhow!("--profile: {}\n  {spec}\n  {}^", e.msg, " ".repeat(e.column(spec) - 1))
            })?;
            if !p.matches_by_itself() {
                names.insert(0, p.name().to_owned());
            }
            ps.put_first(p);
        }
    }
    names.extend(given.iter().filter(|s| !s.contains(':')).map(|s| s.trim().to_owned()));
    let mut seen: Vec<String> = Vec::new();
    names.retain(|n| {
        let fresh = !seen.iter().any(|s| s.eq_ignore_ascii_case(n));
        seen.push(n.clone());
        fresh
    });
    for name in &names {
        let name = name.as_str();
        if ps.get(name).is_none() && !name.eq_ignore_ascii_case(DEFAULT) {
            let known: Vec<&str> = ps.iter().map(|p| p.name()).collect();
            anyhow::bail!(
                "--profile {name}: no such profile (there are: {}); define one with --profile '{name}: CLAUSES'",
                if known.is_empty() { "only default".into() } else { known.join(", ") + ", default" }
            );
        }
        if forced.replace(name.to_owned()).is_some() {
            anyhow::bail!("--profile {name}: one profile can be forced, not several");
        }
    }
    Ok(ps)
}

/// A picked library query: its name, its NFD with the parameters given,
/// and the options its pack gives its signals (`signals:`).
#[derive(Clone, Debug)]
pub(crate) struct Picked {
    name: String,
    nfd: String,
    pins: Vec<(String, nerka_core::SignalOptions)>,
}

/// The picks of an expansion that give signals (not the excluded ones).
pub(crate) fn picked(e: &pack::Expansion, lib: &Library) -> Vec<Picked> {
    (e.parts.iter())
        .filter(|part| part.role != Role::Exclude)
        .map(|part| Picked {
            name: part.query.clone(),
            nfd: e.part_nfd(part).to_owned(),
            pins: lib.get(&part.query).map(|(_, q)| q.signals.clone()).unwrap_or_default(),
        })
        .collect()
}

/// The `--signal` definitions and `@time` for `source`, with the signals its
/// files' profiles switch on (a `--signal` of the same name wins), the
/// picked library queries' (as a tab's), then an agent's on these files: as in the window, an agent's signal loses to any
/// other source's (signals.md, ai.md).
pub(crate) fn signals_for(run: &Run, view: &Opened) -> Signals {
    let source = &*view.source;
    let mut s = run.signals.for_source(source);
    let from = run.options.profiles.signals_for(&source.info().reading);
    for c in &from.clashes {
        eprintln!("nerka: note: {c}");
    }
    for d in from.signals {
        match s.get(d.name()) {
            None => s.set(d),
            Some(_) => eprintln!(
                "nerka: note: @{} of profile {} isn't used: a signal of that name is given already",
                d.name(),
                d.profiles().join(", ")
            ),
        }
    }
    // The picked library queries' signals, as a tab's (review 2026-12-19 R8).
    let picked = run.picked.borrow();
    let parts: Vec<nerka_core::QueryPart<'_>> =
        picked.iter().map(|p| nerka_core::QueryPart { name: &p.name, nfd: &p.nfd, pins: &p.pins }).collect();
    for d in nerka_core::query_signals(&parts, source, &|_| None) {
        if s.get(d.name()).is_none() {
            s.set(d);
        }
    }
    // The signals an agent defined on these files in a window, as the
    // window has them (one of a name another source has is left out).
    for d in agent_signals(run, view) {
        if s.get(d.name()).is_none() {
            s.set(d);
        }
    }
    s
}

/// Compile an NFD query for a source, with a caret under the error.
pub(crate) fn compile(run: &Run, query: &str, view: &Opened) -> Result<Query> {
    let source = &*view.source;
    // `--signal` definitions, and `@time` on files that know their time.
    let signals = signals_for(run, view);
    let q = Query::compile_in(query, source.schema(), &signals)
        .map_err(|e| anyhow::anyhow!("{}\n  {query}\n  {}", e.at(query), e.caret(query)))?;
    // What it can't find, said before it finds nothing (review 2026-11-08 R8,
    // 2026-11-09 R2).
    for w in nerka_core::query_warnings(&q, source) {
        eprintln!("nerka: warning: {w}");
    }
    Ok(q)
}

/// `bookmark` in a query: the bookmarks of the log (its `.nerka-marks`),
/// on the lines of `source` their anchors find.
pub(crate) fn with_marks(filter: Filter, view: &Opened) -> Result<Filter> {
    if !filter.uses_bookmarks() {
        return Ok(filter);
    }
    let marks = Bookmarks::load_for_view(&view.paths, &*view.source).context("reading the bookmarks")?;
    Ok(filter.with_bookmarks(&std::sync::Arc::new(marks)))
}
