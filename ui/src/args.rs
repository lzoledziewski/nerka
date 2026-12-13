//! `nerka-gui`'s command line: the window's own options, and the library
//! picks and spec lines shared with `nerka` (`nerka_core::args`), so both
//! spell and read them the same (owner, 2026-12-12).

use std::ffi::OsString;
use std::path::PathBuf;

use nerka_core::args::{PickArgs, SpecArgs};

#[derive(clap::Parser, Debug, Default)]
#[command(
    name = "nerka-gui",
    version,
    about = "Opens log files (several: one view) in a window. With only files given, a nerka window \
             already open takes them.",
    max_term_width = 100
)]
pub struct GuiArgs {
    /// Filter with an NFD query.
    #[arg(short = 'q', long = "query", value_name = "NFD", group = "filter")]
    pub query: Option<String>,
    /// Filter with a regex.
    #[arg(short = 'r', long = "regex", value_name = "RE", group = "filter")]
    pub regex: Option<String>,
    /// Filter with plain text.
    #[arg(short = 't', long = "text", value_name = "TEXT", group = "filter")]
    pub text: Option<String>,
    #[command(flatten)]
    pub picks: PickArgs,
    /// Pick a library query for its signals (Signal): its named groups.
    #[arg(long = "signal-pick", value_name = "ID")]
    pub signal_pick: Vec<String>,
    /// Put a library query in the Search box.
    #[arg(long = "search-pick", value_name = "ID")]
    pub search_pick: Vec<String>,
    /// Colour the lines a picked library query matches.
    #[arg(long, value_name = "ID")]
    pub highlight: Vec<String>,
    /// Show the library.
    #[arg(long)]
    pub library: bool,
    #[command(flatten)]
    pub spec: SpecArgs,
    /// Plot a signal.
    #[arg(long, value_name = "NAME")]
    pub plot: Vec<String>,
    /// The plot in a window of its own.
    #[arg(long = "plot-window")]
    pub plot_window: bool,
    /// Open the Patterns window and run it.
    #[arg(long)]
    pub patterns: bool,
    /// A horizontal line in a plotted lane: `NAME=VALUE[:LABEL]`.
    #[arg(long, value_name = "NAME=VALUE[:LABEL]")]
    pub marker: Vec<String>,
    /// A time cursor in the plot (a time, or seconds).
    #[arg(long, value_name = "TIME")]
    pub cursor: Vec<String>,
    /// A new window, even if one is open.
    #[arg(long = "new-window")]
    pub new_window: bool,
    /// The window's name.
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,
    /// Open the newest recent session (a window is kept as one when it
    /// closes: 🕘 Recent).
    #[arg(long)]
    pub restore: bool,
    /// Open a session file (*.nerka-session).
    #[arg(long, value_name = "FILE")]
    pub session: Option<PathBuf>,
    /// Once loaded and drawn, save the window as a PNG and close (checks and
    /// CI); the plot's own window goes to PATH-plot.png, the Patterns window
    /// to PATH-patterns.png.
    #[arg(long, value_name = "PATH")]
    pub screenshot: Option<PathBuf>,
    /// A tab moved from another window: its filter, search and selection,
    /// as a preset file (deleted once read).
    #[arg(long = "preset-file", hide = true)]
    pub preset_file: Option<PathBuf>,
    /// The files (several: one view).
    #[arg(value_name = "FILE")]
    pub files: Vec<PathBuf>,
}

impl GuiArgs {
    /// The filter given (`-q`, `-r` or `-t`) as (history tag, text): the tags
    /// the search history uses.
    pub fn filter(&self) -> Option<(&'static str, String)> {
        [("query", &self.query), ("regex", &self.regex), ("text", &self.text)]
            .into_iter()
            .find_map(|(tag, v)| v.clone().map(|v| (tag, v)))
    }
}

/// Whether anything but files was given: then a running window doesn't take
/// the files (review 2026-11-09, R7: an option left out of a list of them
/// handed the files over and dropped the option). After `--` only files
/// follow.
pub fn options_given(args: &[OsString]) -> bool {
    args.iter().map(|a| a.to_string_lossy()).take_while(|a| a != "--").any(|a| a.starts_with('-') && a.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parse(args: &[&str]) -> Result<GuiArgs, clap::Error> {
        GuiArgs::try_parse_from(std::iter::once("nerka-gui").chain(args.iter().copied()))
    }

    #[test]
    fn the_filter_and_the_picks_as_in_the_cli() {
        let a = parse(&["-q", "level >= WARN", "--pick", "a.x", "-l", "net", "-x", "a.z", "app.log"]).unwrap();
        assert_eq!(a.filter(), Some(("query", "level >= WARN".to_owned())));
        assert_eq!(a.picks.pick, ["a.x"]);
        assert_eq!(a.picks.pick_label, ["net"]);
        assert_eq!(a.picks.exclude, ["a.z"]);
        assert_eq!(a.files, [PathBuf::from("app.log")]);
        assert_eq!(parse(&["-r", "a|b"]).unwrap().filter(), Some(("regex", "a|b".to_owned())));
        assert_eq!(parse(&["-t", "x"]).unwrap().filter(), Some(("text", "x".to_owned())));
    }

    #[test]
    fn one_filter_only() {
        let e = parse(&["-q", "a", "-r", "b"]).unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn an_unknown_option_is_an_error_not_a_file() {
        let e = parse(&["--plto", "x", "app.log"]).unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::UnknownArgument);
        // After `--`, a file may start with `-`.
        assert_eq!(parse(&["--", "-odd.log"]).unwrap().files, [PathBuf::from("-odd.log")]);
    }

    #[test]
    fn files_alone_go_to_a_running_window() {
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(!options_given(&os(&["a.log", "b.log"])));
        assert!(!options_given(&os(&["--", "-odd.log"])));
        assert!(options_given(&os(&["a.log", "--new-window"])));
        assert!(options_given(&os(&["-q", "x", "a.log"])));
    }
}
