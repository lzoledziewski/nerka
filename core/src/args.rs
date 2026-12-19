//! Command-line options `nerka` and `nerka-gui` share, defined once (owner,
//! 2026-12-12): the library picks and the spec lines a run adds. Each
//! program flattens these into its own parser, so an option is spelled,
//! described and read the same in both. Behind the `args` feature: the
//! engine itself doesn't parse command lines.
//!
//! How the files are read (capture ports, protocols, records, profiles,
//! times, merging) stays the CLI's: the window has Settings for it.

use std::path::PathBuf;

use crate::pack::{ParamValue, ParamValues, Pick, Selection};

/// Library queries picked on the command line: the Selection's roles, each
/// by query or by label, and the parameters' values.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct PickArgs {
    /// Include a library query (pack.query; repeatable).
    #[arg(long = "pick", value_name = "ID")]
    pub pick: Vec<String>,
    /// Include every library query with this label (or one below it).
    #[arg(short = 'l', long = "pick-label", visible_alias = "label", value_name = "LABEL")]
    pub pick_label: Vec<String>,
    /// Require a library query (AND): kept lines must match it too.
    #[arg(long = "require", value_name = "ID")]
    pub require: Vec<String>,
    /// Require every library query with this label (each one ANDed).
    #[arg(short = 'R', long = "require-label", value_name = "LABEL")]
    pub require_label: Vec<String>,
    /// Exclude a library query (AND NOT).
    #[arg(short = 'x', long = "exclude", value_name = "ID")]
    pub exclude: Vec<String>,
    /// Exclude every library query with this label.
    #[arg(short = 'X', long = "exclude-label", value_name = "LABEL")]
    pub exclude_label: Vec<String>,
    /// A library parameter's value, escaped where it is used: NAME=VALUE.
    /// Given again for a name: another value, and each query using it an
    /// instance per value.
    #[arg(short = 'p', long = "param", value_name = "NAME=VALUE")]
    pub param: Vec<String>,
    /// A library parameter's value inserted as regex syntax inside regexes:
    /// NAME=VALUE.
    #[arg(long = "raw-param", value_name = "NAME=VALUE")]
    pub raw_param: Vec<String>,
}

impl PickArgs {
    /// No query or label picked (parameters alone pick nothing).
    pub fn is_empty(&self) -> bool {
        self.pick.is_empty()
            && self.pick_label.is_empty()
            && self.require.is_empty()
            && self.require_label.is_empty()
            && self.exclude.is_empty()
            && self.exclude_label.is_empty()
    }

    /// The picks as a selection: in each role the queries first, then the
    /// labels, each in command-line order.
    pub fn selection(&self) -> Selection {
        let picks = |ids: &[String], labels: &[String]| -> Vec<Pick> {
            ids.iter().map(|q| Pick::Query(q.clone())).chain(labels.iter().map(|l| Pick::Label(l.clone()))).collect()
        };
        Selection {
            include: picks(&self.pick, &self.pick_label),
            require: picks(&self.require, &self.require_label),
            exclude: picks(&self.exclude, &self.exclude_label),
            signal: Vec::new(),
        }
    }

    /// The parameters' values by name, in command-line order (`--param`
    /// before `--raw-param`); an option without `=` is an error naming it.
    pub fn values(&self) -> Result<ParamValues, String> {
        let mut values = ParamValues::new();
        for (list, raw) in [(&self.param, false), (&self.raw_param, true)] {
            for kv in list {
                let (k, v) = kv.split_once('=').ok_or_else(|| format!("expected NAME=VALUE, got '{kv}'"))?;
                values.entry(k.to_owned()).or_default().push(ParamValue { value: v.to_owned(), raw });
            }
        }
        Ok(values)
    }
}

/// What a run adds to the saved setup: packs, FIBEX files, and signals,
/// lifecycles and checks given as spec lines. For this run only: nothing
/// here is saved.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct SpecArgs {
    /// Load query packs from a .nerka-pack file or a folder of them
    /// (repeatable), besides the per-user pack folder.
    #[arg(long, global = true, value_name = "DIR|FILE")]
    pub pack: Vec<PathBuf>,
    /// FIBEX file describing DLT non-verbose messages (repeatable): their
    /// payload is shown as text, and their APID / CTID / level come from
    /// it. Given: these instead of the files saved to load at start.
    #[arg(long, global = true, value_name = "FILE")]
    pub fibex: Vec<PathBuf>,
    /// Define a signal for `@name` in queries (repeatable):
    /// `NAME[(GROUP)][:num|enum|time][:all|filtered][:per(LIFECYCLE)][:default(VALUE)][:value(EXPR)]=QUERY`,
    /// e.g. `'speed=/speed=(?<speed>\d+)/'`; `value(EXPR)` works the value
    /// out on the line (`'kmh:value($v * 3.6)=/speed=(?<v>\d+)/'`, see
    /// docs/user/signals.md).
    #[arg(long, global = true, value_name = "SPEC")]
    pub signal: Vec<String>,
    /// Define a lifecycle of one entity (repeatable): NAME: CLAUSES, e.g.
    /// 'ecu1: lines ecu == ECU1; reset uptime; planned {sys.shutdown}'
    /// (`{pack.query}`: a library query). It is a signal too (`@ecu1`, its
    /// number); signals reset with it with `:per(ecu1)`.
    #[arg(long, global = true, value_name = "SPEC")]
    pub lifecycle: Vec<String>,
    /// Define a check (repeatable): NAME: lines QUERY; TEST[; per
    /// LIFECYCLE], e.g. 'storm: lines raw ~ /retry/; rate 20 per 10s'.
    /// Tests: exists, count [OP N], rate N per DUR, gap DUR, then QUERY
    /// within DUR, missing QUERY within DUR, value first|last|min|max. Rate,
    /// gap, then and missing expect lines in time order.
    #[arg(long, global = true, value_name = "SPEC")]
    pub check: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Both {
        #[command(flatten)]
        picks: PickArgs,
        #[command(flatten)]
        spec: SpecArgs,
    }

    fn parse(args: &[&str]) -> Both {
        Both::try_parse_from(std::iter::once("t").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn picks_make_a_selection_queries_before_labels() {
        let b = parse(&["-l", "net", "--pick", "a.x", "--require", "a.y", "-R", "boot", "-x", "a.z", "-X", "noise"]);
        let s = b.picks.selection();
        assert_eq!(s.include, [Pick::Query("a.x".into()), Pick::Label("net".into())]);
        assert_eq!(s.require, [Pick::Query("a.y".into()), Pick::Label("boot".into())]);
        assert_eq!(s.exclude, [Pick::Query("a.z".into()), Pick::Label("noise".into())]);
        assert!(!b.picks.is_empty());
        // `--label` stays as the old spelling of `--pick-label`.
        assert_eq!(parse(&["--label", "net"]).picks.pick_label, ["net"]);
    }

    #[test]
    fn params_keep_their_order_and_kind() {
        let b = parse(&["-p", "cam=CAM1", "--raw-param", "cam=CAM[23]", "-p", "cam=CAM4"]);
        assert!(b.picks.is_empty(), "parameters alone pick nothing");
        let v = b.picks.values().unwrap();
        let cam: Vec<_> = v["cam"].iter().map(|p| (p.value.as_str(), p.raw)).collect();
        assert_eq!(cam, [("CAM1", false), ("CAM4", false), ("CAM[23]", true)]);
        assert_eq!(parse(&["-p", "cam"]).picks.values().unwrap_err(), "expected NAME=VALUE, got 'cam'");
    }

    #[test]
    fn spec_lines_are_kept_as_given() {
        let b = parse(&["--signal", "v=/v=(?<v>\\d+)/", "--check", "c: lines /x/; exists", "--pack", "p/"]);
        assert_eq!(b.spec.signal, ["v=/v=(?<v>\\d+)/"]);
        assert_eq!(b.spec.check, ["c: lines /x/; exists"]);
        assert_eq!(b.spec.pack, [PathBuf::from("p/")]);
    }
}
