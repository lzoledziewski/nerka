//! What the user saved in nerka-gui, for every front end: the files in
//! `<config>/nerka` ([`crate::config_dir`]) that say how logs are analysed,
//! and how they are read. The GUI writes them; the CLI (and an agent
//! through it) reads them the same way, so a command on the user's
//! computer sees what their window sees (`--no-saved` leaves them out).
//!
//! - `checks`: the checks (✔ Checks), one spec a line, `off` ones too.
//! - `signals`: the signals and lifecycles (📈 Signals), one spec a line.
//! - `prefs`: nerka-gui's preferences; of them, how captures are read
//!   (ports, rules, protocols off, MF4 times, the unpack limit), the FIBEX
//!   files loaded at start, local time or UTC and merging by time
//!   ([`Reading`]).
//! - `protocols/`: protocol definitions (`.ksy`) loaded in Settings.
//! - `records`: per file, how it is split into rows, a profile forced on
//!   it, its times' offset (the Records… and Files windows).
//! - `agent-signals`: per file, the signals an agent defined there.
//!
//! Parsing is the items' own ([`SpecList`]: checks, signals, profiles;
//! [`Reading::parse`], …); this module knows where they are and says
//! what couldn't be read, by file and line. A missing file means none.

use crate::check::Checks;
use crate::input::OpenOptions;
use crate::input::capture::route::Route;
use crate::input::proto::ksy::KsyProtocol;
use crate::input::proto::{LoadedProtocol, Protocol};
use crate::input::records::RecordSplit;
use crate::signal::{SignalDef, Signals};
use std::path::{Path, PathBuf};

/// The saved checks' file.
pub fn checks_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("checks"))
}

/// The saved signals' and lifecycles' file.
pub fn signals_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("signals"))
}

/// Items read from a saved file, and what couldn't be (`PATH: line N: …`).
#[derive(Debug, Default)]
pub struct Loaded<T> {
    pub items: T,
    /// The file they came from (none: there's no config folder).
    pub path: Option<PathBuf>,
    pub errors: Vec<String>,
}

/// A saved list of named definitions, one spec a line (`#` comments):
/// the checks, the signals and lifecycles, the profiles. Reading and
/// writing the file is the same for each; what a line is, is the item's.
pub trait SpecList: Default + Clone {
    type Item: Clone;
    /// The comment line the file starts with.
    fn header() -> &'static str;
    /// One line as an item; the error says where (`at`).
    fn parse_item(line: &str) -> Result<Self::Item, String>;
    fn item_name(item: &Self::Item) -> &str;
    fn get_item(&self, name: &str) -> Option<Self::Item>;
    /// Add `item`, in place of one of its name.
    fn set_item(&mut self, item: Self::Item);
    fn remove_item(&mut self, name: &str);
    /// What the file holds, in order: each item's name and spec (signals
    /// from queries, files or checks aren't the user's to save).
    fn saved(&self) -> Vec<(String, String)>;

    /// Read a saved file: the items, and an error per line that isn't one
    /// (`line N: …`).
    fn parse_text(text: &str) -> (Self, Vec<String>) {
        let (mut out, mut errors) = (Self::default(), Vec::new());
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match Self::parse_item(line) {
                Ok(item) => out.set_item(item),
                Err(e) => errors.push(format!("line {}: {e}", i + 1)),
            }
        }
        (out, errors)
    }

    /// As the saved file holds them: the header, then a spec a line.
    fn to_text(&self) -> String {
        let mut out = format!("{}\n", Self::header());
        for (_, spec) in self.saved() {
            out += &spec;
            out.push('\n');
        }
        out
    }
}

/// A saved file's text; `None` when it doesn't exist (or there's no config
/// folder), an error when it can't be read.
fn read(path: Option<&PathBuf>) -> Result<Option<String>, String> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn load<T: Default>(path: Option<PathBuf>, parse: impl Fn(&str) -> (T, Vec<String>)) -> Loaded<T> {
    match read(path.as_ref()) {
        Ok(Some(text)) => {
            let (items, errors) = parse(&text);
            let shown = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            let errors = errors.into_iter().map(|e| format!("{shown}: {e}")).collect();
            Loaded { items, path, errors }
        }
        Ok(None) => Loaded { items: T::default(), path, errors: Vec::new() },
        Err(e) => Loaded { items: T::default(), path, errors: vec![e] },
    }
}

/// The saved checks, `off` ones included ([`Checks::run_all`] runs those
/// on).
pub fn checks() -> Loaded<Checks> {
    load(checks_path(), Checks::parse_text)
}

/// The saved signals and lifecycles, `off` ones included
/// ([`Signals::on`] keeps those on). Lifecycles that use library queries
/// are as written: [`Signals::resolve_lifecycles`] expands them.
pub fn signals() -> Loaded<Signals> {
    load(signals_path(), Signals::parse_text)
}

/// nerka-gui's preferences (`key=value` lines; its own keys too).
pub fn prefs_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("prefs"))
}

/// The protocol definitions (`.ksy`) nerka-gui loaded (Settings).
pub fn protocols_dir() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("protocols"))
}

/// The per-file choices (nerka-gui's Records… and Files windows).
pub fn records_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("records"))
}

/// How files are read, as nerka-gui's settings say (the `prefs` keys of
/// Settings → Captures and the Signals panel's FIBEX **Load at start**).
/// `None`: not set there, the default holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    /// UDP destination ports of DLT, SOME/IP and syslog in captures.
    pub dlt_ports: Option<Vec<u16>>,
    pub someip_ports: Option<Vec<u16>>,
    pub syslog_ports: Option<Vec<u16>>,
    /// Rules saying which datagrams are a protocol's (`route=NAME:RULE`):
    /// a protocol given rules uses these instead of its defaults.
    pub routes: Vec<Route>,
    /// Protocols not read in captures.
    pub disabled: Vec<String>,
    /// An MF4 start time marked as local time is read in this computer's zone.
    pub mf4_local_time: Option<bool>,
    /// The unpack cache's size limit, in bytes.
    pub unpack_limit: Option<u64>,
    /// The Signals panel's FIBEX **Load at start**.
    pub fibex_autoload: Option<bool>,
    /// The FIBEX files last loaded there ([`Reading::fibex_at_start`]).
    pub fibex_files: Vec<PathBuf>,
    /// Times shown, and read without a zone, in local time (Settings →
    /// Times → Show), else UTC (the CLI follows it).
    pub local_time: Option<bool>,
    /// Several files that know their times interleaved by time (a tab's
    /// **Sort by time**, the last choice).
    pub merge_by_time: Option<bool>,
}

impl Reading {
    /// Read from the `prefs` text; unknown keys and bad values are left out
    /// (as nerka-gui does: an old or hand-edited file never fails).
    pub fn parse(text: &str) -> Reading {
        let mut r = Reading::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "dlt_ports" => r.dlt_ports = parse_ports(value).or(r.dlt_ports),
                "someip_ports" => r.someip_ports = parse_ports(value).or(r.someip_ports),
                "syslog_ports" => r.syslog_ports = parse_ports(value).or(r.syslog_ports),
                "route" => r.routes.extend(value.parse::<Route>().ok()),
                "disabled_protocols" => r.disabled = value.split_whitespace().map(str::to_owned).collect(),
                "mf4_local_time" => r.mf4_local_time = parse_flag(value).or(r.mf4_local_time),
                "local_time" => r.local_time = parse_flag(value).or(r.local_time),
                "merge_by_time" => r.merge_by_time = parse_flag(value).or(r.merge_by_time),
                "unpack_limit_gib" => r.unpack_limit = parse_gib(value).map(|g| g << 30).or(r.unpack_limit),
                "fibex_autoload" => r.fibex_autoload = parse_flag(value).or(r.fibex_autoload),
                "fibex_file" if !value.is_empty() => r.fibex_files.push(PathBuf::from(value)),
                _ => {}
            }
        }
        r
    }

    /// The FIBEX files loaded at every start: none without **Load at start**.
    pub fn fibex_at_start(&self) -> &[PathBuf] {
        if self.fibex_autoload == Some(true) { &self.fibex_files } else { &[] }
    }

    /// How files are opened with these settings: the ports, rules and
    /// protocols off of captures, MF4 times and the unpack cache (in
    /// [`crate::cache_dir`]); what isn't set, the defaults. The FIBEX,
    /// protocol definitions, profiles and what is remembered per file
    /// ([`add_remembered`]) are the caller's to add.
    pub fn open_options(&self) -> OpenOptions {
        let mut o = OpenOptions::default();
        let c = &mut o.capture;
        for (saved, ports) in [
            (&self.dlt_ports, &mut c.dlt_udp_ports),
            (&self.someip_ports, &mut c.someip_udp_ports),
            (&self.syslog_ports, &mut c.syslog_udp_ports),
        ] {
            if let Some(p) = saved {
                ports.clone_from(p);
            }
        }
        c.routes.clone_from(&self.routes);
        c.disabled.clone_from(&self.disabled);
        c.mf4_local_time = self.mf4_local_time.unwrap_or(true);
        c.unpack.dir = crate::cache_dir();
        if let Some(limit) = self.unpack_limit {
            c.unpack.limit = limit;
        }
        o
    }
}

fn parse_flag(s: &str) -> Option<bool> {
    match s {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Ports as typed: numbers separated by spaces or commas; at least one,
/// none zero.
pub fn parse_ports(s: &str) -> Option<Vec<u16>> {
    let mut v = Vec::new();
    for w in s.split([' ', ',']).filter(|w| !w.is_empty()) {
        match w.parse::<u16>() {
            Ok(p) if p != 0 => {
                if !v.contains(&p) {
                    v.push(p);
                }
            }
            _ => return None,
        }
    }
    (!v.is_empty()).then_some(v)
}

/// A size limit as typed, in GiB: a whole number from 1 to 1024.
pub fn parse_gib(s: &str) -> Option<u64> {
    s.trim().parse().ok().filter(|n| (1..=1024).contains(n))
}

/// How files are read, as saved (defaults where nothing is).
pub fn reading() -> Loaded<Reading> {
    load(prefs_path(), |t| (Reading::parse(t), Vec::new()))
}

/// A protocol definition file: read, or why not.
pub struct ProtocolFile {
    pub path: PathBuf,
    pub loaded: Result<LoadedProtocol, String>,
}

/// The `.ksy` files of `dir`, by file name. A definition named like one
/// before it is refused.
pub fn load_protocols(dir: &Path) -> Vec<ProtocolFile> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ksy")))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    let mut out: Vec<ProtocolFile> = Vec::new();
    for path in paths {
        let loaded = KsyProtocol::load(&path).map_err(|e| short_error(&e.to_string(), &path)).and_then(|p| {
            let taken =
                out.iter().any(|d| d.loaded.as_ref().is_ok_and(|l| l.protocol.name().eq_ignore_ascii_case(p.name())));
            if taken {
                return Err(format!("a protocol named {} is loaded already", p.name()));
            }
            Ok(LoadedProtocol::new(std::sync::Arc::new(p)))
        });
        out.push(ProtocolFile { path, loaded });
    }
    out
}

/// An error without the file's path at its start (the caller names it).
fn short_error(e: &str, path: &Path) -> String {
    e.strip_prefix(&format!("{}: ", path.display())).unwrap_or(e).to_owned()
}

/// The saved protocol definitions that load; the others as errors
/// (`PATH: why`).
pub fn protocols() -> Loaded<Vec<LoadedProtocol>> {
    let Some(dir) = protocols_dir() else { return Loaded::default() };
    let (mut items, mut errors) = (Vec::new(), Vec::new());
    for f in load_protocols(&dir) {
        match f.loaded {
            Ok(p) => items.push(p),
            Err(e) => errors.push(format!("{}: {e}", f.path.display())),
        }
    }
    Loaded { items, path: Some(dir), errors }
}

/// (path, spec) of every file in the per-file memory.
fn read_memo() -> Vec<(PathBuf, String)> {
    let text = records_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).map(|(spec, path)| (PathBuf::from(path), spec.to_owned())).collect()
}

/// What a memo line remembers: `profile`, `offset`, or `records`.
fn kind_of(spec: &str) -> &'static str {
    if spec.starts_with("profile=") {
        "profile"
    } else if spec.starts_with("offset=") {
        "offset"
    } else {
        "records"
    }
}

/// Whether a remembered path is `path`: the same text, or the same file (a
/// window keeps the path it was given; a command may be given another).
pub(crate) fn is_file(remembered: &Path, path: &Path) -> bool {
    remembered == path
        || matches!((std::fs::canonicalize(remembered), std::fs::canonicalize(path)), (Ok(a), Ok(b)) if a == b)
}

/// The remembered `kind` of `path` (its spec, without `kind=` for a
/// profile or an offset).
fn recall(path: &Path, kind: &str) -> Option<String> {
    let (_, spec) = read_memo().into_iter().find(|(p, s)| kind_of(s) == kind && is_file(p, path))?;
    Some(spec.strip_prefix(&format!("{kind}=")).map_or(spec.clone(), str::to_owned))
}

/// Remember `spec` as `path`'s `kind` (`None`: forget it). Records lines
/// come first, so an older nerka finds them.
fn keep(path: &Path, kind: &str, spec: Option<String>) -> std::io::Result<()> {
    let Some(file) = records_path() else { return Ok(()) };
    let mut memo: Vec<(PathBuf, String)> =
        read_memo().into_iter().filter(|(p, s)| !(kind_of(s) == kind && is_file(p, path))).collect();
    if let Some(spec) = spec {
        memo.push((path.to_path_buf(), spec));
    }
    memo.sort_by_key(|(_, s)| kind_of(s) != "records");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::write_atomic(file, memo.iter().map(|(p, s)| format!("{s}\t{}\n", p.display())).collect::<String>())
}

/// How `path` was last split into rows (`None`: automatic).
pub fn remembered_split(path: &Path) -> Option<RecordSplit> {
    recall(path, "records").and_then(|spec| RecordSplit::parse(&spec).ok())
}

/// Remember how `path` is split (`None`, automatic: forget it).
pub fn remember_split(path: &Path, split: Option<&RecordSplit>) -> std::io::Result<()> {
    keep(path, "records", split.map(RecordSplit::spec))
}

/// The profile forced on `path` (`None`: chosen by its rules).
pub fn remembered_profile(path: &Path) -> Option<String> {
    recall(path, "profile").filter(|n| !n.is_empty())
}

/// Remember the profile forced on `path` (`None`: forget it).
pub fn remember_profile(path: &Path, name: Option<&str>) -> std::io::Result<()> {
    keep(path, "profile", name.map(|n| format!("profile={n}")))
}

/// The offset of `path`'s times, in seconds (0: none).
pub fn remembered_offset(path: &Path) -> f64 {
    recall(path, "offset").and_then(|o| crate::time::parse_offset(&o)).unwrap_or(0.0)
}

/// Remember the offset of `path`'s times (0: forget it).
pub fn remember_offset(path: &Path, offset: f64) -> std::io::Result<()> {
    keep(path, "offset", (offset != 0.0).then(|| format!("offset={}", crate::time::format_offset(offset))))
}

/// Add to `options` what is remembered for each of `paths` (Records…,
/// Files): how it is split, a profile forced on it, its times' offset.
/// What `options` gives already wins: a split for every file
/// ([`OpenOptions::records`]) or for this one, a profile forced on every
/// file or on this one, an offset for this one.
pub fn add_remembered(options: &mut OpenOptions, paths: &[PathBuf]) {
    add_remembered_from(&read_memo(), options, paths);
}

/// Whether `list` gives something for `path`.
fn given<T>(list: &[(PathBuf, T)], path: &Path) -> bool {
    list.iter().any(|(q, _)| q == path)
}

fn add_remembered_from(memo: &[(PathBuf, String)], options: &mut OpenOptions, paths: &[PathBuf]) {
    let recall = |path: &Path, kind: &str| {
        let (_, spec) = memo.iter().find(|(p, s)| kind_of(s) == kind && is_file(p, path))?;
        Some(spec.strip_prefix(&format!("{kind}=")).unwrap_or(spec).to_owned())
    };
    for p in paths.iter().filter(|p| p.as_path() != Path::new("-")) {
        if options.records.is_none()
            && !given(&options.records_for, p)
            && let Some(split) = recall(p, "records").and_then(|s| RecordSplit::parse(&s).ok())
        {
            options.records_for.push((p.clone(), split));
        }
        if options.profile.is_none()
            && !given(&options.profile_for, p)
            && let Some(name) = recall(p, "profile").filter(|n| !n.is_empty())
        {
            options.profile_for.push((p.clone(), name));
        }
        let offset = recall(p, "offset").and_then(|o| crate::time::parse_offset(&o)).unwrap_or(0.0);
        if offset != 0.0 && !given(&options.offset_for, p) {
            options.offset_for.push((p.clone(), (offset * 1e9).round() as i64));
        }
    }
}

/// The signals an agent defined on files through a window (`add_signal`),
/// remembered per file until the user keeps them (`spec<TAB>path` a line).
pub fn agent_signals_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("agent-signals"))
}

fn read_pairs(file: &Path) -> Vec<(PathBuf, String)> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).map(|(spec, path)| (PathBuf::from(path), spec.to_owned())).collect()
}

/// The signals agents defined on any of `paths`, as remembered in `file`
/// (one of a name; a line that isn't a signal is left out).
pub fn agent_signals_in(file: &Path, paths: &[PathBuf]) -> Vec<SignalDef> {
    let mut out: Vec<SignalDef> = Vec::new();
    for (_, spec) in read_pairs(file).into_iter().filter(|(p, _)| paths.iter().any(|q| is_file(p, q))) {
        if let Ok(d) = SignalDef::parse_spec(&spec)
            && !out.iter().any(|o| o.name() == d.name())
        {
            out.push(d);
        }
    }
    out
}

/// The signals agents defined on any of `paths` ([`agent_signals_path`]).
pub fn agent_signals(paths: &[PathBuf]) -> Vec<SignalDef> {
    agent_signals_path().map(|f| agent_signals_in(&f, paths)).unwrap_or_default()
}

/// Remember `signals` as the agents' on each of `paths` in `file`, in
/// place of what was remembered for them.
pub fn remember_agent_signals_in(file: &Path, paths: &[PathBuf], signals: &[SignalDef]) -> std::io::Result<()> {
    let mut memo: Vec<(PathBuf, String)> =
        read_pairs(file).into_iter().filter(|(p, _)| !paths.iter().any(|q| is_file(p, q))).collect();
    for p in paths {
        memo.extend(signals.iter().map(|d| (p.clone(), d.spec())));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::write_atomic(file, memo.iter().map(|(p, s)| format!("{s}\t{}\n", p.display())).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_read_with_its_bad_lines_named() {
        let d = std::env::temp_dir().join(format!("nerka-saved-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("checks");
        std::fs::write(&p, "# nerka checks\ncrash: lines type == fatal; exists\nnot a check\n").unwrap();
        let l = load(Some(p.clone()), Checks::parse_text);
        assert_eq!(l.items.iter().map(|c| c.name()).collect::<Vec<_>>(), ["crash"]);
        assert_eq!(l.errors.len(), 1);
        assert!(l.errors[0].starts_with(&format!("{}: line 3: ", p.display())), "{:?}", l.errors);
        // A file that isn't there: none, no error.
        let l = load(Some(d.join("nope")), Checks::parse_text);
        assert!(l.items.iter().next().is_none() && l.errors.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn how_files_are_read_from_the_prefs() {
        let text = "mode=auto\ndlt_ports=3490 3491\nsomeip_ports=0\nroute=DLT:port=3492,src=10.0.0.0/8\nroute=bad\n\
                    disabled_protocols=syslog SOMEIP\nmf4_local_time=false\nunpack_limit_gib=2\nfibex_autoload=false\n\
                    fibex_file=C:\\fx\\ecu1.xml\n";
        let r = Reading::parse(text);
        assert_eq!(r.dlt_ports, Some(vec![3490, 3491]));
        assert_eq!(r.someip_ports, None, "a bad value: the default");
        assert_eq!(r.routes.len(), 1);
        assert_eq!(r.disabled, ["syslog", "SOMEIP"]);
        assert_eq!((r.mf4_local_time, r.unpack_limit), (Some(false), Some(2 << 30)));
        assert_eq!((r.local_time, r.merge_by_time), (None, None), "not saved: the defaults");
        let r2 = Reading::parse("local_time=true\nmerge_by_time=true\n");
        assert_eq!((r2.local_time, r2.merge_by_time), (Some(true), Some(true)));
        assert!(r.fibex_at_start().is_empty(), "files only with Load at start");
        assert_eq!(r.fibex_files.len(), 1, "but kept for Settings");
        let r = Reading::parse(&text.replace("fibex_autoload=false", "fibex_autoload=true"));
        assert_eq!(r.fibex_at_start(), [PathBuf::from("C:\\fx\\ecu1.xml")]);
    }

    #[test]
    fn settings_become_open_options() {
        let o = Reading::default().open_options();
        let d = OpenOptions::default();
        assert_eq!(o.capture.dlt_udp_ports, d.capture.dlt_udp_ports, "nothing saved: the defaults");
        assert_eq!(o.capture.unpack.limit, d.capture.unpack.limit);
        assert!(o.capture.mf4_local_time, "MF4 local times read as local by default");
        let r = Reading::parse(
            "dlt_ports=3500\nroute=DLT:3501\ndisabled_protocols=syslog\nmf4_local_time=false\nunpack_limit_gib=3\n",
        );
        let o = r.open_options();
        assert_eq!(o.capture.dlt_udp_ports, [3500]);
        assert_eq!(o.capture.someip_udp_ports, d.capture.someip_udp_ports);
        assert_eq!(o.capture.routes, r.routes);
        assert_eq!(o.capture.disabled, ["syslog"]);
        assert_eq!((o.capture.mf4_local_time, o.capture.unpack.limit), (false, 3 << 30));
        assert_eq!(o.capture.unpack.dir, crate::cache_dir());
    }

    #[test]
    fn what_is_remembered_per_file_is_added_unless_given() {
        let (a, b) = (PathBuf::from("a.log"), PathBuf::from("b.log"));
        let memo = vec![
            (a.clone(), "lines".to_owned()),
            (a.clone(), "profile=web".to_owned()),
            (a.clone(), "offset=+1s".to_owned()),
            (b.clone(), "offset=-2s".to_owned()),
        ];
        let mut o = OpenOptions::default();
        add_remembered_from(&memo, &mut o, &[a.clone(), b.clone(), PathBuf::from("-")]);
        assert_eq!(o.records_for, [(a.clone(), RecordSplit::Lines)]);
        assert_eq!(o.profile_for, [(a.clone(), "web".to_owned())]);
        assert_eq!(o.offset_for, [(a.clone(), 1_000_000_000), (b.clone(), -2_000_000_000)]);
        // Given: for every file, or for this one.
        let mut o = OpenOptions {
            records: Some(RecordSplit::Json),
            profile: Some("other".into()),
            offset_for: vec![(a.clone(), 5)],
            ..Default::default()
        };
        add_remembered_from(&memo, &mut o, &[a.clone(), b.clone()]);
        assert!(o.records_for.is_empty() && o.profile_for.is_empty());
        assert_eq!(o.offset_for, [(a, 5), (b, -2_000_000_000)]);
    }

    #[test]
    fn an_agents_signals_by_file() {
        let d = std::env::temp_dir().join(format!("nerka-saved-agent-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (memo, a, b) = (d.join("agent-signals"), d.join("a.dlt"), d.join("b.dlt"));
        let s = SignalDef::parse_spec("v=/v=(?<v>\\d+)/").unwrap();
        remember_agent_signals_in(&memo, std::slice::from_ref(&a), std::slice::from_ref(&s)).unwrap();
        assert_eq!(agent_signals_in(&memo, std::slice::from_ref(&a)).len(), 1);
        assert!(agent_signals_in(&memo, &[b]).is_empty());
        remember_agent_signals_in(&memo, std::slice::from_ref(&a), &[]).unwrap();
        assert!(agent_signals_in(&memo, &[a]).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
