//! `nerka` — command line front end to the Nerka engine.
//!
//! ```text
//! nerka open   app.log          (plain text or DLT, picked by content)
//! nerka search -i 'error|timeout' app.log
//! nerka filter 'level >= ERROR AND raw ~ /SSL|CERT/' app.log
//! nerka lines  app.log 1000 1050
//! nerka filter --json -m 20 'level >= ERROR' app.log   (JSON Lines, at most 20)
//! nerka open --json trace.dlt                       (what a file is: fields, time, levels)
//! nerka help nfd                                    (the query language)
//! nerka marks  app.log
//! nerka packs                                       (list loaded query packs)
//! nerka expand -q vision.frame_drops -p cam=CAM1    (pack picks -> plain NFD)
//! nerka search --in 'level >= WARN' timeout app.log (search inside a filter)
//! nerka search --in 'ecu == SOCB' -l ota app.log     (per pack query)
//! nerka --signal 'v=/v=(?<v>\d+)/' filter '@v > 100' app.log   (signals)
//! nerka --fibex ecu1.xml filter 'apid == NAV' trace.dlt         (non-verbose DLT)
//! nerka --lifecycle 'ecu1: lines ecu == ECU1; reset uptime' lifecycles trace.dlt   (ECU1's boots)
//! nerka --check 'stall: lines raw ~ /net down/; missing raw ~ /ota/ within 30s' check trace.dlt
//! nerka export -o mine.nerka-bundle --only packs --only check:storm   (settings bundle)
//! nerka import --dry-run theirs.nerka-bundle
//! ```

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use nerka_core::agent;
use nerka_core::bundle::{Bundle, Choice, Item, Kind, Status, Store};
use nerka_core::json::{Value, string as js};
use nerka_core::pack::{self, Expansion, Library, ParamValue, Pick, Role, Selection};
use nerka_core::pattern::{self, PatternConfig, PatternOptions};
use nerka_core::{
    Bookmarks, Filter, LineNo, LogSource, Matcher, MatcherOptions, Progress, Query, SearchSet, SignalDef, Signals,
    search, search_within,
};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

mod commands;
mod help;
mod mcp;
mod open;
mod output;
mod saved;
mod summary;
use commands::*;
use help::*;
use open::*;
use output::*;
use saved::*;
use summary::summary;

#[derive(Parser)]
#[command(
    name = "nerka",
    version,
    about = "Fast log analysis: filter, search, signals, lifecycles and checks over text, JSON, DLT and captures",
    after_help = "Exit status: 0 lines found (or done), 1 no line found (filter, search), an issue                   (--strict) or an invalid item (import), 2 an error.",
    disable_help_subcommand = true
)]
struct Cli {
    /// Load query packs from a .nerka-pack file or a directory of them
    /// (repeatable), besides the per-user pack directory.
    #[arg(long, global = true, value_name = "DIR|FILE")]
    pack: Vec<PathBuf>,
    /// Leave out what is saved in the config folder (what nerka-gui saved:
    /// checks, signals, lifecycles, the user's packs, profiles, pattern
    /// settings, how captures and files are read): only this command line
    /// counts.
    #[arg(long = "no-saved", global = true)]
    no_saved: bool,
    /// UDP destination port that carries DLT in captures (pcap, pcapng,
    /// MF4; repeatable). Default: as saved in nerka-gui's Settings, else 3490.
    #[arg(long = "dlt-port", global = true, value_name = "PORT")]
    dlt_port: Vec<u16>,
    /// UDP destination port that carries SOME/IP in captures (repeatable).
    /// Default: as saved, else 30490 (service discovery); services use ports
    /// of their own.
    #[arg(long = "someip-port", global = true, value_name = "PORT")]
    someip_port: Vec<u16>,
    /// UDP destination port that carries syslog in captures (repeatable).
    /// Default: as saved, else 514.
    #[arg(long = "syslog-port", global = true, value_name = "PORT")]
    syslog_port: Vec<u16>,
    /// A protocol definition (`.ksy`: a Kaitai Struct structure with a
    /// `-nerka:` section; repeatable) for messages in captures; give it
    /// ports with --protocol-port. See docs/user/protocol-definitions.md.
    #[arg(long, global = true, value_name = "FILE")]
    protocol: Vec<PathBuf>,
    /// UDP destination port of a protocol, by its name (repeatable):
    /// NAME=PORT, e.g. 'MYPROTO=40000'; short for --route NAME:PORT.
    #[arg(long = "protocol-port", global = true, value_name = "NAME=PORT")]
    protocol_port: Vec<String>,
    /// Which datagrams in captures are a protocol's (repeatable): NAME:RULE,
    /// a rule being a port or range, or conditions on what matters, e.g.
    /// 'DLT:port=3490,src=10.0.0.0/8' or 'MYPROTO:port=40000,vlan=5' (keys
    /// port, sport, src, dst, vlan; `*`: every datagram). A protocol given
    /// rules here uses only these; the most specific rule wins.
    #[arg(long, global = true, value_name = "NAME:RULE")]
    route: Vec<String>,
    /// Don't read this protocol in captures (repeatable): DLT, SOMEIP,
    /// syslog or a --protocol's name.
    #[arg(long = "disable-protocol", global = true, value_name = "NAME")]
    disable_protocol: Vec<String>,
    /// Folder compressed MF4 data is unpacked into (default: the per-user
    /// cache folder); unpacked once, reused when the file is opened again.
    #[arg(long = "unpack-dir", global = true, value_name = "DIR")]
    unpack_dir: Option<PathBuf>,
    /// FIBEX file describing DLT non-verbose messages (repeatable): their
    /// payload is shown as text, and their APID / CTID / level come from it.
    /// Default: the files nerka-gui loads at start (Load at start), if any.
    #[arg(long, global = true, value_name = "FILE")]
    fibex: Vec<PathBuf>,
    /// Define a signal for `@name` in queries (repeatable):
    /// `NAME[(GROUP)][:num|enum|time][:all|filtered][:per(LIFECYCLE)][:default(VALUE)]=QUERY`,
    /// e.g. `'speed=/speed=(?<speed>\d+)/'`.
    #[arg(long, global = true, value_name = "SPEC")]
    signal: Vec<String>,
    /// Define a lifecycle of one entity (repeatable): NAME: CLAUSES, e.g.
    /// 'ecu1: lines ecu == ECU1; reset uptime; planned {sys.shutdown}'
    /// (`{pack.query}`: a library query, from --pack). It is a signal too
    /// (`@ecu1`, its number); signals reset with it with `:per(ecu1)`.
    #[arg(long, global = true, value_name = "SPEC")]
    lifecycle: Vec<String>,
    /// Define a check (repeatable): NAME: lines QUERY; TEST[; per
    /// LIFECYCLE], e.g. 'storm: lines raw ~ /retry/; rate 20 per 10s'.
    /// Tests: exists, count [OP N], rate N per DUR, gap DUR, then QUERY
    /// within DUR, missing QUERY within DUR, value first|last|min|max. Rate,
    /// gap, then and missing expect lines in time order (several files: --merge).
    #[arg(long, global = true, value_name = "SPEC")]
    check: Vec<String>,
    /// Show times (DLT's time column, signals) in this computer's local
    /// time and read times without a zone as local. Default: as saved in
    /// nerka-gui's Settings (Times → Show), else local. JSON is UTC always.
    #[arg(long = "local-time", global = true, conflicts_with = "utc")]
    local_time: bool,
    /// Show and read times in UTC, whatever nerka-gui's Settings say.
    #[arg(long, global = true)]
    utc: bool,
    /// Read an MF4 start time marked as local time as UTC instead of in
    /// this computer's zone.
    #[arg(long = "mf4-utc", global = true)]
    mf4_utc: bool,
    /// Read text files as records: `start=/REGEX/` (a line matching it
    /// starts a record), `blank` (blank lines separate them), `sep=/REGEX/`
    /// (lines matching it separate them), `json` (keys are fields), `lines`,
    /// or `auto` (the default: JSON if the file looks like JSON, else lines).
    #[arg(long, global = true, value_name = "SPEC")]
    records: Option<String>,
    /// Several files: their lines sorted by time (when every file knows
    /// its lines' times: DLT, captures, text with a time; ties in the order
    /// given); else one after another, in the order they start (when every
    /// file knows its times, as nerka-gui opens them), or else in the order
    /// given. Default: as nerka-gui's tabs last did (Sort by time).
    #[arg(long, global = true, conflicts_with = "keep_order")]
    merge: bool,
    /// Several files one after another, not merged, whatever nerka-gui's
    /// tabs last did.
    #[arg(long = "keep-order", global = true)]
    keep_order: bool,
    /// How text files are read (repeatable): `NAME` forces that profile
    /// on every text file (a saved one, or `default`); `NAME: CLAUSES`
    /// defines one for this run, chosen by its rules before the saved ones
    /// (with neither `name` nor `first`: forced on every text file), e.g. `'app: name *.log; time /^(?<time>\S+ \S+)/; zone local'`.
    /// Clauses: name GLOBS, first /REGEX/, records SPEC, time auto|none|/REGEX/,
    /// zone utc|local|+HH:MM, numbers s|ms|us|ns|auto, signal SPEC.
    #[arg(long, global = true, value_name = "NAME|SPEC")]
    profile: Vec<String>,
    /// Move a file's times (repeatable): FILE=OFFSET, the file as given or
    /// its name, e.g. 'ecu1.dlt=+3h' or 'app.log=-0.250s'.
    #[arg(long, global = true, value_name = "FILE=OFFSET")]
    offset: Vec<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Index a file (several: one view) and print statistics (lines, size,
    /// throughput), its fields, protocols and what was skipped.
    #[command(alias = "info")]
    Open {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Print one JSON object: files, format, size, lines, index,
        /// columns, fields (name, kind, costly), protocols, first and last
        /// time, lines per level, how each file was read, notes.
        #[arg(long)]
        json: bool,
    },
    /// An MCP server (stdio) for an AI agent of your choice: its tools work
    /// on the files open in a nerka window, and change what you see there
    /// (docs/user/agents.md).
    Mcp {
        /// The window's process id (default: NERKA_WINDOW, else the window
        /// focused last).
        #[arg(long, value_name = "PID")]
        window: Option<u32>,
        /// Print the MCP configuration (JSON) to put in a client's settings.
        #[arg(long, conflicts_with = "install")]
        config: bool,
        /// Register `nerka mcp` with an AI client by running its own `mcp
        /// add`: claude, codex or gemini.
        #[arg(long, value_name = "CLIENT")]
        install: Option<String>,
    },
    /// Help: the commands, `help COMMAND`, `help nfd` (the query language),
    /// `help fields FILE…` (the fields queries can use on those files),
    /// `help agent` (how to analyse with nerka, for AI agents) or `help
    /// skill` (the same as a SKILL.md).
    Help {
        #[arg(value_name = "TOPIC")]
        topic: Vec<String>,
    },
    /// Print lines matching a regex (like grep -n). With --in, search only
    /// the lines of a filter. With pack picks (-q, -l, -x, -X) instead of a
    /// pattern, print which query matched each line. Several files: one
    /// view, each line as FILE:LINE:.
    Search {
        #[arg(required = true, num_args = 1.., value_names = ["PATTERN", "FILE"])]
        args: Vec<String>,
        /// Only search the lines matching this NFD filter.
        #[arg(long = "in", value_name = "FILTER")]
        within: Option<String>,
        #[command(flatten)]
        picks: PickArgs,
        /// Case-insensitive.
        #[arg(short = 'i', long)]
        ignore_case: bool,
        /// Pattern is a literal string.
        #[arg(short = 'F', long)]
        fixed: bool,
        /// Select non-matching lines.
        #[arg(short = 'v', long)]
        invert: bool,
        #[command(flatten)]
        out: OutputArgs,
    },
    /// Print lines matching an NFD query, e.g. 'level >= ERROR AND raw ~ /SSL/'.
    /// Several files: one view (`file` is a field), each line as FILE:LINE:.
    Filter {
        /// The NFD query.
        query: String,
        /// The files: text, DLT, captures (pcap, pcapng, MF4).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Also every line up to this long before each match, by time
        /// (30s, 500ms, 2m): what led to it. Matches are marked `>`, `--`
        /// stands between windows apart.
        #[arg(long, value_name = "DUR")]
        before: Option<String>,
        /// Also every line up to this long after each match, by time.
        #[arg(long, value_name = "DUR")]
        after: Option<String>,
        #[command(flatten)]
        out: OutputArgs,
    },
    /// Group lines into patterns (experimental): message templates with
    /// `<*>` where the values differ, most lines first, each with its count,
    /// first line and (with --queries) an NFD query finding its lines.
    Patterns {
        /// The files (several: one view).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Only the lines matching this NFD filter.
        #[arg(long = "in", value_name = "FILTER")]
        within: Option<String>,
        #[command(flatten)]
        engine: PatternArgs,
        /// Print at most this many patterns (0: all).
        #[arg(short = 'n', long, default_value_t = 30)]
        top: usize,
        /// The rarest patterns first.
        #[arg(long)]
        rare: bool,
        /// Also print each slot's values: lines, first and last line.
        #[arg(long)]
        values: bool,
        /// Also print each pattern's NFD query.
        #[arg(long)]
        queries: bool,
        /// Also print each pattern's first N lines (0: all), with their
        /// line numbers.
        #[arg(short = 'l', long, value_name = "N")]
        lines: Option<usize>,
        /// Print one JSON object: `total`, `patterns` (each with what the
        /// options above add) and `more`.
        #[arg(long)]
        json: bool,
        /// Print timing to stderr.
        #[arg(long)]
        stats: bool,
    },
    /// Write the files' lines with every word made up, so a trace can be
    /// shared (for tuning patterns, a bug report): the messages keep their
    /// structure, and so their patterns. DLT stays DLT (times, levels and
    /// IDs kept); other files become text.
    Anonymize {
        /// The files (several: one view).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// The file to write.
        #[arg(short = 'o', long, value_name = "OUT")]
        output: PathBuf,
        /// Only the lines matching this NFD filter.
        #[arg(long = "in", value_name = "FILTER")]
        within: Option<String>,
        /// A word to keep as it is (repeatable; any case).
        #[arg(long, value_name = "WORD")]
        keep: Vec<String>,
        /// The same seed makes the same words (default: a random one, so
        /// nobody can map them back).
        #[arg(long)]
        seed: Option<String>,
        /// Make up DLT ECU, application and context IDs too.
        #[arg(long)]
        ids: bool,
    },
    /// Compare two sets of lines (experimental): two files, or one file's
    /// lines of two filters (--a, --b). Lines are grouped into patterns across
    /// both, then what differs is listed: patterns and slot values new in B,
    /// gone from B, then those more or less often, surest first.
    Compare {
        /// A_FILE B_FILE, or one FILE with --a and --b.
        #[arg(required = true, num_args = 1..=2, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Set A: only the lines matching this NFD filter.
        #[arg(long = "a", value_name = "FILTER")]
        a: Option<String>,
        /// Set B: only the lines matching this NFD filter.
        #[arg(long = "b", value_name = "FILTER")]
        b: Option<String>,
        /// Both sets: only the lines matching this NFD filter.
        #[arg(long = "in", value_name = "FILTER")]
        within: Option<String>,
        #[command(flatten)]
        engine: PatternArgs,
        /// A change in count at least this sure is `changed`, a less sure
        /// one `same`: G², 3.84 is p = 0.05, 10.8 is p = 0.001.
        #[arg(long, default_value_t = pattern::MIN_SCORE)]
        min_score: f64,
        /// What to list, comma-separated: new, gone, changed, same (in
        /// both, not changed: the same behaviour on both sides), or all.
        #[arg(long, value_name = "LIST", default_value = "new,gone,changed", value_parser = pattern::Listed::parse_changes)]
        show: [bool; 4],
        /// Which rows: all, patterns (no slot values) or values (slot
        /// values only).
        #[arg(long, value_name = "ROWS", default_value = "all", value_parser = pattern::Rows::parse)]
        rows: pattern::Rows,
        /// Print at most this many differences (0: all).
        #[arg(short = 'n', long, default_value_t = 30)]
        top: usize,
        /// Also print each pattern's NFD query.
        #[arg(long)]
        queries: bool,
        /// Print one JSON object: `a`, `b`, `differences` and `more`.
        #[arg(long)]
        json: bool,
        /// Print timing to stderr.
        #[arg(long)]
        stats: bool,
    },
    /// Expand pack picks into plain NFD and print it.
    Expand {
        #[command(flatten)]
        picks: PickArgs,
        /// Also print each picked query's part of the expansion.
        #[arg(long)]
        parts: bool,
    },
    /// List the loaded packs and their queries.
    Packs,
    /// List the bookmarks saved for a file (its `.nerka-marks`), or add,
    /// change or remove one: an agent's findings, there when the file is
    /// opened in the window (an open window takes them in when it gets
    /// the focus back).
    Marks {
        file: PathBuf,
        /// Print JSON Lines: line, name, note, author, unsure (its anchor
        /// didn't find its line), raw.
        #[arg(long)]
        json: bool,
        /// Bookmark this line (from 1), or change the bookmark there; prints it.
        #[arg(long, value_name = "LINE")]
        add: Option<u64>,
        /// With --add: its note.
        #[arg(long, requires = "add")]
        note: Option<String>,
        /// With --add: its name (default: the first free of B1, B2…).
        #[arg(long, requires = "add")]
        name: Option<String>,
        /// With --add: who made it, `ai` by default for a new one; `--by ''`:
        /// the user's (a user's own bookmark changes only so).
        #[arg(long, requires = "add", value_name = "WHO")]
        by: Option<String>,
        /// Remove the bookmark on this line (from 1).
        #[arg(long, value_name = "LINE", conflicts_with = "add")]
        remove: Option<u64>,
    },
    /// Print a 1-based inclusive range of lines, each with its number.
    Lines {
        file: PathBuf,
        /// The first line (1-based).
        from: u64,
        /// The last line (included).
        to: u64,
        /// Do not prefix lines with their number.
        #[arg(short = 'N', long)]
        no_line_numbers: bool,
        #[command(flatten)]
        json: JsonArgs,
    },
    /// Run the checks on a file: the saved ones that are on (nerka-gui's
    /// ✔ Checks) and every --check; issues and facts, overall and per
    /// lifecycle (`per`).
    Check {
        /// The files (several: one view).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Only this check, on or off (default: every check that is on).
        #[arg(short = 'n', long)]
        name: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// Fail (exit status 1) if an issue shows up.
        #[arg(long)]
        strict: bool,
        /// Also print the evidence: up to this many places per result.
        #[arg(short = 'e', long, value_name = "N", default_value_t = 0)]
        evidence: usize,
    },
    /// Summarise a file in one go: what it is, its lifecycles (each run, how
    /// it ended) and its checks' results overall and per run, with the
    /// saved lifecycles and checks and every --lifecycle and --check;
    /// with --preset, its filter's lines too.
    Summary {
        /// The files (several: one view).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// A preset, by name (saved in nerka-gui) or a .nerka-preset file:
        /// how many lines its filter keeps, overall and per run, and its
        /// queries' signals for the checks.
        #[arg(long, value_name = "NAME|FILE")]
        preset: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// Fail (exit status 1) if a check finds an issue.
        #[arg(long)]
        strict: bool,
        /// Pieces of evidence per check result, with their lines.
        #[arg(short = 'e', long, value_name = "N", default_value_t = 1)]
        evidence: usize,
    },
    /// Print the lifecycles (the saved ones that are on, and --lifecycle)
    /// of a file: when each starts and
    /// how it ends, and where the definition and the uptime disagree
    /// (findings, on stderr).
    Lifecycles {
        /// The files (several: one view).
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Only this lifecycle (default: all defined).
        #[arg(short = 'n', long)]
        name: Option<String>,
        /// Print JSON (the lifecycles and an `issues` array).
        #[arg(long)]
        json: bool,
        /// Fail (exit status 1) if there are findings.
        #[arg(long)]
        strict: bool,
        /// Also count the lines of each lifecycle matching this NFD query.
        #[arg(long, value_name = "QUERY")]
        count: Option<String>,
    },
    /// Export the analysis setup of the per-user config folder (packs,
    /// presets, plots, checks, signals, profiles) as a settings bundle.
    Export {
        /// Write the bundle to FILE (default: stdout).
        #[arg(short = 'o', long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Only these items (repeatable): a KIND (pack, preset, plot, check,
        /// signal; or plural) or KIND:NAME.
        #[arg(long, value_name = "KIND[:NAME]")]
        only: Vec<String>,
    },
    /// Import a settings bundle into the per-user config folder: a line per
    /// item (new, same, different, invalid) and what was done with it.
    /// Exits 1 if an item was invalid (the others are imported).
    Import {
        /// The bundle (`-`: stdin).
        file: PathBuf,
        /// Only print what it would do.
        #[arg(long)]
        dry_run: bool,
        /// Items that differ from yours: keep both (theirs renamed
        /// NAME_imported), take theirs (yours backed up first), or keep mine.
        #[arg(long, value_enum, default_value_t = Conflicts::Both)]
        conflicts: Conflicts,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Conflicts {
    Both,
    Theirs,
    Mine,
}

/// What a pattern run's stages did (`--stats`).
fn engine_stats(s: &pattern::PatternStats) -> String {
    let mut out = format!(
        "stage 1: {} templates {:.2?} | stage 2: {:.2?}, kept apart: {} new slots, {} side, {} rules",
        s.templates, s.stage1, s.stage2, s.apart, s.side, s.rules
    );
    if s.ignored != [0, 0] {
        out += &format!(" | ignored {} lines", s.ignored[0] + s.ignored[1]);
    }
    out
}

/// How `patterns` and `compare` group lines.
#[derive(clap::Args)]
struct PatternArgs {
    /// Group this field's text (default: `payload` if the file has it,
    /// else the line).
    #[arg(long)]
    field: Option<String>,
    /// How alike a message must be to join a template (0–1; the setting
    /// `similarity`).
    #[arg(long)]
    similarity: Option<f32>,
    /// Don't merge templates by alignment (Drain's templates only; the
    /// setting `merge off`).
    #[arg(long)]
    no_merge: bool,
    /// Settings and rules (default: the saved ones, `<config>/nerka/patterns`;
    /// `-`: none, the defaults).
    #[arg(long, value_name = "FILE")]
    pattern_config: Option<PathBuf>,
    /// A setting for this run, after the configuration's (repeatable):
    /// `similarity=0.7`, `header=sample 16 min 4`.
    #[arg(long = "set", value_name = "KEY=VALUE")]
    set: Vec<String>,
    /// A rule for this run, after the configuration's (repeatable):
    /// `'apid == NAV: keep Elapsed'`.
    #[arg(long = "rule", value_name = "RULE")]
    rules: Vec<String>,
}

impl PatternArgs {
    /// The options: the configuration, then `--set`, `--rule`,
    /// `--similarity`, `--no-merge`.
    fn options(self, run: &Run, lines: bool) -> Result<PatternOptions> {
        let mut config = match &self.pattern_config {
            Some(p) if p == Path::new("-") => PatternConfig::default(),
            Some(p) => {
                let text = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
                PatternConfig::parse(&text).map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?
            }
            None if !run.saved => PatternConfig::default(),
            None => PatternConfig::load_saved().map_err(anyhow::Error::msg)?,
        };
        for s in &self.set {
            config.set(s).map_err(|e| anyhow::anyhow!("--set {s}: {e}"))?;
        }
        for r in &self.rules {
            config.add_rule(r).map_err(|e| anyhow::anyhow!("--rule {r}: {e}"))?;
        }
        if let Some(s) = self.similarity {
            config.set(&format!("similarity {s}")).map_err(|e| anyhow::anyhow!("--similarity: {e}"))?;
        }
        if self.no_merge {
            config.settings.merge = false;
        }
        Ok(PatternOptions { field: self.field, lines, config })
    }
}

/// `--json` for commands that print lines.
#[derive(clap::Args)]
struct JsonArgs {
    /// Print JSON Lines: an object per line, `{"file", "line", "time",
    /// "level", "raw"}` (time in UTC, RFC 3339; null where none).
    #[arg(long)]
    json: bool,
    /// With --json: also these fields, typed, as `"fields": {…}`
    /// (comma-separated; `nerka help fields FILE` lists them).
    #[arg(long, value_delimiter = ',', value_name = "FIELD,…", requires = "json")]
    fields: Vec<String>,
    /// Each line at most N characters, cut with `…` (with --json: its
    /// `raw`, its length as `"raw_chars"`); 0: whole, the default.
    #[arg(long, value_name = "N", default_value_t = 0)]
    width: usize,
}

#[derive(clap::Args)]
struct OutputArgs {
    /// Only print the number of matching lines (and, for pack picks, the
    /// hits per query); -m and --skip don't change it.
    #[arg(short = 'c', long)]
    count: bool,
    /// Print at most N lines; how many more there are goes to stderr
    /// (with --json: a last `{"more": N, "skip": K}` line).
    #[arg(short = 'm', long = "max-count", value_name = "N")]
    max: Option<u64>,
    /// Leave out the first N lines (with -m: the next page).
    #[arg(long, value_name = "N", default_value_t = 0)]
    skip: u64,
    /// grep's -n: line numbers are printed anyway (accepted, nothing to do).
    #[arg(short = 'n', long = "line-number", hide = true)]
    _line_number: bool,
    #[command(flatten)]
    json: JsonArgs,
    /// Do not prefix lines with their number.
    #[arg(short = 'N', long)]
    no_line_numbers: bool,
    /// Print timing to stderr.
    #[arg(long)]
    stats: bool,
}

/// Queries picked from the packs.
#[derive(clap::Args)]
struct PickArgs {
    /// Include a query (pack.query); repeatable.
    #[arg(short = 'q', long = "query", value_name = "ID")]
    queries: Vec<String>,
    /// Include every query with this label (or one below it).
    #[arg(short = 'l', long = "label")]
    labels: Vec<String>,
    /// Require a query (AND): kept lines must match it too.
    #[arg(short = 'r', long = "require", value_name = "ID")]
    require: Vec<String>,
    /// Require every query with this label (each one ANDed).
    #[arg(short = 'R', long = "require-label", value_name = "LABEL")]
    require_labels: Vec<String>,
    /// Exclude a query (AND NOT).
    #[arg(short = 'x', long = "exclude", value_name = "ID")]
    exclude: Vec<String>,
    /// Exclude every query with this label.
    #[arg(short = 'X', long = "exclude-label", value_name = "LABEL")]
    exclude_labels: Vec<String>,
    /// Parameter value, escaped where it is used: NAME=VALUE. Given again for
    /// a name: another value, and each query using it an instance per value.
    #[arg(short = 'p', long = "param", value_name = "NAME=VALUE")]
    params: Vec<String>,
    /// Parameter value inserted as regex syntax inside regexes: NAME=VALUE.
    #[arg(long = "raw-param", value_name = "NAME=VALUE")]
    raw_params: Vec<String>,
}

impl PickArgs {
    fn is_empty(&self) -> bool {
        self.queries.is_empty()
            && self.labels.is_empty()
            && self.require.is_empty()
            && self.require_labels.is_empty()
            && self.exclude.is_empty()
            && self.exclude_labels.is_empty()
    }

    /// Queries come before labels, each in command-line order. A parameter
    /// given several times has several values: each query using it is an
    /// instance per value.
    fn expand(&self, lib: &Library) -> Result<Expansion> {
        let picks = |ids: &[String], labels: &[String]| -> Vec<Pick> {
            ids.iter().map(|q| Pick::Query(q.clone())).chain(labels.iter().map(|l| Pick::Label(l.clone()))).collect()
        };
        let sel = Selection {
            include: picks(&self.queries, &self.labels),
            require: picks(&self.require, &self.require_labels),
            exclude: picks(&self.exclude, &self.exclude_labels),
            signal: Vec::new(),
        };
        let mut values = pack::ParamValues::new();
        for (list, raw) in [(&self.params, false), (&self.raw_params, true)] {
            for kv in list {
                let (k, v) = kv.split_once('=').with_context(|| format!("expected NAME=VALUE, got '{kv}'"))?;
                values.entry(k.to_owned()).or_default().push(ParamValue { value: v.to_owned(), raw });
            }
        }
        Ok(pack::expand_values(&sel, lib, &values)?)
    }
}

/// Whether `name` was given on this command line (`--check`,
/// `--lifecycle`, `--signal`), not only saved.
fn given_here(run: &Run, name: &str) -> bool {
    run.given.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// The per-user pack directory (if it exists) plus every `--pack`.
fn library(run: &Run, extra: &[PathBuf]) -> Result<Library> {
    let mut lib = Library::new();
    for p in pack::default_dir().filter(|d| run.saved && d.is_dir()).iter().chain(extra) {
        lib.load(p)?;
    }
    Ok(lib)
}

use agent::locator;

fn mib_per_s(bytes: u64, d: std::time::Duration) -> f64 {
    bytes as f64 / 1024.0 / 1024.0 / d.as_secs_f64().max(1e-9)
}

/// Exit status 1 (grep's "nothing found", owner 2026-11-24): no line
/// found, an issue with `--strict`, an invalid item on import; the message
/// (if any) goes to stderr. Every other error exits 2.
#[derive(Debug)]
struct Status1(String);

impl std::fmt::Display for Status1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Status1 {}

/// Exit with status 1 and `msg` on stderr (empty: nothing said).
fn status1(msg: impl Into<String>) -> anyhow::Error {
    Status1(msg.into()).into()
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // `nerka search … | head` closes the pipe early: not an error.
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) => {
            std::process::ExitCode::SUCCESS
        }
        Err(e) if e.downcast_ref::<Status1>().is_some() => {
            let msg = e.to_string();
            if !msg.is_empty() {
                eprintln!("nerka: {msg}");
            }
            std::process::ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("nerka: {e:#}");
            std::process::ExitCode::from(2)
        }
    }
}

/// What a run of nerka is given once, on its command line and in the
/// saved settings, and every command reads: built in [`run`], passed on.
#[derive(Default)]
struct Run {
    /// What nerka-gui saved counts (not `--no-saved`).
    saved: bool,
    /// How files are opened (`--dlt-port`, `--someip-port`, …).
    options: nerka_core::OpenOptions,
    /// Several files are merged by time (`--merge`, or nerka-gui's tabs).
    merge: bool,
    /// `--offset` (file as given, nanoseconds).
    offsets: Vec<(String, i64)>,
    /// The saved signals and lifecycles that are on, and `--signal`s.
    signals: Signals,
    /// The names `--signal`, `--lifecycle` and `--check` give: `nerka open`
    /// tells them from saved ones.
    given: Vec<String>,
    /// The `--check` specs.
    checks: Vec<String>,
}

fn run() -> Result<()> {
    // Git Bash turns an argument like `start=/^x/` or `/timeout/` into a
    // Windows path before nerka sees it (the evaluation).
    if cfg!(windows) && std::env::args().skip(1).any(|a| a.contains(":/Program Files/Git/")) {
        eprintln!(
            "nerka: warning: Git Bash turned an argument with /…/ into a Windows path (…/Program Files/Git/…): \
             set MSYS_NO_PATHCONV=1 first"
        );
    }
    let cli = Cli::parse();
    let mut run = Run { saved: !cli.no_saved, ..Run::default() };
    // Packs are read only by the commands that use them: a typo in a path
    // would otherwise look like a query that isn't there (review 2026-11-29 R8).
    if let Some(p) = cli.pack.iter().find(|p| !p.exists()) {
        anyhow::bail!("--pack {}: no such file or folder", p.display());
    }
    // A config folder written by an earlier nerka: to this one's formats.
    if let Some(m) = nerka_core::bundle::Store::user().filter(|_| run.saved).and_then(|s| s.upgrade().message()) {
        eprintln!("nerka: {m}");
    }
    // How files are read, as nerka-gui saved it; this command line's options
    // replace it.
    let reading = if run.saved { nerka_core::saved::reading().items } else { Default::default() };
    let mut options = reading.open_options();
    if !cli.dlt_port.is_empty() {
        options.capture.dlt_udp_ports = cli.dlt_port.clone();
    }
    if !cli.someip_port.is_empty() {
        options.capture.someip_udp_ports = cli.someip_port.clone();
    }
    if !cli.syslog_port.is_empty() {
        options.capture.syslog_udp_ports = cli.syslog_port.clone();
    }
    capture_protocols(&run, &cli, &reading, &mut options.capture)?;
    if let Some(dir) = &cli.unpack_dir {
        options.capture.unpack.dir = Some(dir.clone());
    }
    if cli.mf4_utc {
        options.capture.mf4_local_time = false;
    }
    if let Some(spec) = &cli.records {
        options.records = nerka_core::input::records::RecordSplit::parse_choice(spec)?;
    }
    // Local time or UTC: the command line's, else as nerka-gui shows times
    // (Settings → Times); with nothing saved, local, nerka-gui's default.
    nerka_core::time::set_local(!cli.utc && (cli.local_time || reading.local_time.unwrap_or(true)));
    options.profiles = std::sync::Arc::new(profiles(run.saved, &cli.profile, &mut options.profile)?);
    for o in &cli.offset {
        let parsed = (o.rsplit_once('='))
            .filter(|(f, _)| !f.trim().is_empty())
            .and_then(|(f, d)| Some((f, nerka_core::time::parse_offset(d)?)));
        let Some((file, d)) = parsed else {
            anyhow::bail!("--offset {o}: expected FILE=OFFSET, e.g. 'ecu1.dlt=+3h' or 'app.log=-0.250s'");
        };
        run.offsets.push((file.to_owned(), (d * 1e9).round() as i64));
    }
    if !cli.fibex.is_empty() {
        options.fibex = Some(std::sync::Arc::new(nerka_core::Fibex::load(&cli.fibex)?));
    } else if !reading.fibex_at_start().is_empty() {
        // nerka-gui's Load at start: the files there are, said if one isn't.
        let (there, gone): (Vec<&PathBuf>, Vec<&PathBuf>) = reading.fibex_at_start().iter().partition(|f| f.is_file());
        for f in gone {
            eprintln!("nerka: warning: saved FIBEX {} isn't there (left out)", f.display());
        }
        if !there.is_empty() {
            match nerka_core::Fibex::load(&there) {
                Ok(f) => options.fibex = Some(std::sync::Arc::new(f)),
                Err(e) => eprintln!("nerka: warning: saved FIBEX files: {e} (left out)"),
            }
        }
    }
    run.options = options;
    // Merged by time: the command line's, else as nerka-gui's tabs last did.
    run.merge = cli.merge || (!cli.keep_order && reading.merge_by_time == Some(true));
    // The saved signals and lifecycles (those on), then this command
    // line's, which replace saved ones of the same name.
    let mut signals = if run.saved { saved_signals(&run, &cli.pack) } else { Signals::default() };
    let mut given = Vec::new();
    for spec in &cli.signal {
        let def = SignalDef::parse_spec(spec).with_context(|| format!("--signal {spec}"))?;
        given.push(def.name().to_owned());
        signals.set(def);
    }
    for spec in &cli.lifecycle {
        let def = nerka_core::lifecycle::LifecycleDef::parse_spec(spec)
            .map_err(|e| anyhow::anyhow!("--lifecycle: {}\n  {spec}\n  {}^", e.msg, " ".repeat(e.column(spec) - 1)))?;
        given.push(def.name().to_owned());
        signals.set(SignalDef::lifecycle(def));
    }
    let checks_given = cli.check.iter().filter_map(|c| nerka_core::check::CheckDef::parse_spec(c).ok());
    given.extend(checks_given.map(|d| d.name().to_owned()));
    run.given = given;
    // Library queries in lifecycles, from the packs.
    if signals.lifecycles().any(|l| !l.unresolved().is_empty())
        && let Some(e) = signals.resolve_lifecycles(&library(&run, &cli.pack)?).into_iter().next()
    {
        anyhow::bail!("{e}");
    }
    run.signals = signals;
    run.checks = cli.check.clone();
    let run = &run;
    let stdout = std::io::stdout().lock();
    let mut out = BufWriter::with_capacity(1 << 16, stdout);

    // Filter and search: whether a line was found (exit status 1 if not).
    let mut found = true;
    match cli.cmd {
        Cmd::Help { topic } => help(run, &topic, &cli.pack, &mut out)?,
        Cmd::Mcp { window, config, install } => {
            let exe = std::env::current_exe().context("finding nerka's own path")?;
            let exe = exe.display().to_string();
            if config {
                let server = Value::object([("command", Value::from(exe.as_str())), ("args", vec!["mcp"].into())]);
                let v = Value::object([("mcpServers", Value::object([("nerka", server)]))]);
                writeln!(out, "{v}")?;
            } else if let Some(client) = install {
                let args: Vec<&str> = match client.to_ascii_lowercase().as_str() {
                    "claude" => vec!["mcp", "add", "--scope", "user", "nerka", "--", &exe, "mcp"],
                    "codex" => vec!["mcp", "add", "nerka", "--", &exe, "mcp"],
                    "gemini" => vec!["mcp", "add", "--scope", "user", "nerka", &exe, "mcp"],
                    other => anyhow::bail!("--install {other}: claude, codex or gemini (others: nerka mcp --config)"),
                };
                let client = client.to_ascii_lowercase();
                eprintln!("nerka: running {client} {}", args.join(" "));
                let status = std::process::Command::new(&client)
                    .args(&args)
                    .status()
                    .with_context(|| format!("{client} isn't on PATH; run it yourself: {client} {}", args.join(" ")))?;
                if !status.success() {
                    anyhow::bail!("{client} mcp add failed ({status})");
                }
            } else {
                out.flush()?;
                drop(out);
                return mcp::serve(window);
            }
        }
        Cmd::Open { files, json: true } => {
            let view = open_silent(run, &files)?;
            let names: Vec<String> = view.paths.iter().map(|p| p.display().to_string()).collect();
            let mut v = agent::summary(&*view.source, &names, view.took.as_secs_f64(), &Progress::new())?;
            let agents: Vec<String> = agent_signals(run, &view).iter().map(|d| d.name().to_owned()).collect();
            let signals = signals_for(run, &view);
            v.push("defined", agent::defined(&signals, &run_checks(run, false)?, &run.given, &agents));
            writeln!(out, "{v}")?;
        }
        Cmd::Open { files, json: false } => cmd_open(run, files, &mut out)?,
        Cmd::Search { args, within, picks, ignore_case, fixed, invert, out: o } => {
            found = cmd_search(run, &cli.pack, args, within, picks, ignore_case, fixed, invert, o, &mut out)?
        }
        Cmd::Filter { query, files, before, after, out: o } => {
            found = cmd_filter(run, query, files, before, after, o, &mut out)?
        }
        Cmd::Patterns { files, within, engine, top, rare, values, queries, lines: show, json, stats } => {
            cmd_patterns(run, files, within, engine, top, rare, values, queries, show, json, stats, &mut out)?
        }
        Cmd::Anonymize { files, output, within, keep, seed, ids } => {
            cmd_anonymize(run, files, output, within, keep, seed, ids)?
        }
        Cmd::Compare { files, a, b, within, engine, min_score, show, rows, top, queries, json, stats } => {
            let listed = pattern::Listed { min_score, changes: show, rows };
            compare(
                run,
                &files,
                [a, b],
                within,
                engine.options(run, false)?,
                &listed,
                top,
                queries,
                json,
                stats,
                &mut out,
            )?;
        }
        Cmd::Expand { picks, parts } => cmd_expand(run, &cli.pack, picks, parts, &mut out)?,
        Cmd::Packs => cmd_packs(run, &cli.pack, &mut out)?,
        Cmd::Export { output, only } => export(output.as_deref(), &only, &mut out)?,
        Cmd::Import { file, dry_run, conflicts } => import(&file, dry_run, conflicts, &mut out)?,
        Cmd::Marks { file, json, add, note, name, by, remove } => {
            cmd_marks(run, file, json, add, note, name, by, remove, &mut out)?
        }
        Cmd::Check { files, name, json, strict, evidence } => {
            let issues = checks(run, &files, name.as_deref(), json, evidence, &cli.pack, &mut out)?;
            if strict && issues > 0 {
                out.flush()?;
                return Err(status1(format!("{issues} issue{} found", if issues == 1 { "" } else { "s" })));
            }
        }
        Cmd::Summary { files, preset, json, strict, evidence } => {
            let issues = summary(run, &files, preset.as_deref(), json, evidence, &cli.pack, &mut out)?;
            if strict && issues > 0 {
                out.flush()?;
                return Err(status1(format!("{issues} issue{} found", if issues == 1 { "" } else { "s" })));
            }
        }
        Cmd::Lifecycles { files, name, json, strict, count } => {
            let found = lifecycles(run, &files, name.as_deref(), count.as_deref(), json, &mut out)?;
            if strict && found > 0 {
                out.flush()?;
                return Err(status1(format!("{found} finding{}", if found == 1 { "" } else { "s" })));
            }
        }
        Cmd::Lines { file, from, to, no_line_numbers, json } => {
            cmd_lines(run, file, from, to, no_line_numbers, json, &mut out)?
        }
    }
    out.flush()?;
    if !found {
        return Err(status1(""));
    }
    Ok(())
}
