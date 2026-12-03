//! Sessions (in the code: workspaces, as [`crate::session`] is the query
//! engine's): a window kept so that it comes back as it was (design
//! `docs/dev/workspaces.md`). Closing a window keeps it as a
//! *recent* session ([`keep_recent`], [`recent`]); `nerka-gui --restore`
//! and **Open recent** bring one back.
//!
//! Each tab is an anonymous preset and plot (owner, 2026-11-29): its
//! selection and boxes are a preset written inline, its plot a plot layout
//! inline, each with the name of the preset or kept plot it came from
//! beside it. Checks, lifecycles and signals are names only (the preset's
//! `checks` / `lifecycles`, the plot's lanes): their definitions are the
//! saved ones when the session is opened, never kept here.
//!
//! File format (`*.nerka-session`, UTF-8), one item per line:
//!
//! ```text
//! nerka-session 1
//! # A comment.
//! name OTA crash
//! front 2
//! show signals checks
//! tab
//! file D:\logs\ecu1.dlt
//! file D:\logs\ecu2.dlt
//! merge
//! at 2 1235
//! from-preset triage
//! preset: preset tab
//! preset: filter auto level >= ERROR
//! preset: checks crash
//! preset: lifecycles ecu1
//! from-plot speeds
//! show-plot
//! plot: plot speeds
//! plot: lane speed events
//! ```
//!
//! ```text
//! file   := "nerka-session" VERSION window* tab*
//! window := "name" TEXT                -- the window's name
//!         | "front" N                  -- the tab in front, from 1
//!         | "show" PANEL*              -- bookmarks, signals, checks, library, plot
//! tab    := "tab" item*
//! item   := "file" PATH                -- in the view's order
//!         | "merge"                    -- sorted by time
//!         | "at" K N                   -- the current line: file K's line N, both from 1
//!         | "line" N                   -- the view's row N (written before 2026-12-01)
//!         | "from-preset" NAME         -- the preset it used (a label)
//!         | "preset:" LINE             -- a line of its preset file
//!         | "from-plot" NAME           -- the kept plot it showed (a label)
//!         | "show-plot"                -- the plot was shown (written before 2026-11-30;
//!                                         -- now the window's `show plot`)
//!         | "plot:" LINE               -- a line of its plot file
//! ```
//!
//! TEXT, PATH, NAME and LINE are the rest of the line (a LINE after one
//! space, kept as it is; a line break in a name or path is written as a
//! space or U+FFFD). Lines count from 1 here, as they are shown: `at` is a
//! line of its file, as the gutter numbers it, so it holds when a file is
//! gone or the files come in another order (review 2026-11-29, R4). A
//! `check` or `signal` line (written before 2026-11-29: a definition of
//! the session only) is skipped. A relative PATH is relative to the
//! session file's folder.
//!
//! **Formats inside:** a session of format 1 holds presets of format 1 and
//! plots of format 1 ([`embedded_formats`]); they are brought to the
//! current formats with [`crate::bundle::upgrade`] before they are read.
//! A migration step for presets or plots (`bundle::STEPS`) therefore needs
//! a new session format too, written with the new formats inside (a test
//! fails until it has one).

use crate::LineNo;
use crate::pack::PackError;
use crate::plot::{PlotLayout, parse_plot};
use crate::preset::{Preset, parse_preset};
use std::path::{Path, PathBuf};

/// File extension of session files.
pub const EXTENSION: &str = "nerka-session";
/// The format written; a file of a newer one is refused.
pub const VERSION: u32 = 1;

/// The formats of the presets and plots inside a session of format
/// `version` (review 2026-12-03: without, a later preset or plot format
/// couldn't read the ones kept in sessions).
pub fn embedded_formats(version: u32) -> (u32, u32) {
    // A row per session format, from 1.
    const FORMATS: [(u32, u32); VERSION as usize] = [(1, 1)];
    FORMATS[(version.clamp(1, VERSION) - 1) as usize]
}

/// How many recent sessions are kept.
pub const RECENT_MAX: usize = 15;

/// A tab of a session.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tab {
    /// Its files, in the view's order.
    pub files: Vec<PathBuf>,
    /// Sorted by time.
    pub merge: bool,
    /// The current line: the file (an index into `files`) and its own line
    /// (0-based).
    pub at: Option<(usize, LineNo)>,
    /// The current line as a row of the view (0-based): a session kept
    /// before 2026-12-01, read only.
    pub line: Option<LineNo>,
    /// Its selection, boxes, checks and lifecycles, as a preset.
    pub preset: Option<Preset>,
    /// The preset it used, if any (a label: the tab shows it).
    pub preset_name: Option<String>,
    /// Its plot's lanes.
    pub plot: Option<PlotLayout>,
    /// The kept plot it showed, if any.
    pub plot_name: Option<String>,
    /// The plot was shown: a session kept before 2026-11-30; now the
    /// window's (`show` holds `plot`).
    pub plot_shown: bool,
}

/// A window: its tabs.
#[derive(Debug, Clone, Default)]
pub struct Workspace {
    pub name: Option<String>,
    pub tabs: Vec<Tab>,
    /// The tab in front (0-based).
    pub front: usize,
    /// Side panels shown: `bookmarks`, `signals`, `checks`, `library`,
    /// `plot`.
    pub show: Vec<String>,
}

impl Workspace {
    /// The file text.
    pub fn serialize(&self) -> String {
        let mut out = format!("nerka-session {VERSION}\n");
        if let Some(n) = self.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            // One line (R18): a line break would end it.
            let n: String = n.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            out += &format!("name {n}\n");
        }
        if self.front > 0 {
            out += &format!("front {}\n", self.front + 1);
        }
        if !self.show.is_empty() {
            out += &format!("show {}\n", self.show.join(" "));
        }
        for t in &self.tabs {
            out += "tab\n";
            for f in &t.files {
                let f: String =
                    f.display().to_string().chars().map(|c| if c.is_control() { '\u{FFFD}' } else { c }).collect();
                out += &format!("file {f}\n");
            }
            if t.merge {
                out += "merge\n";
            }
            match (t.at, t.line) {
                (Some((k, l)), _) => out += &format!("at {} {}\n", k + 1, l + 1),
                (None, Some(l)) => out += &format!("line {}\n", l + 1),
                (None, None) => {}
            }
            if let Some(n) = &t.preset_name {
                out += &format!("from-preset {n}\n");
            }
            if let Some(p) = &t.preset {
                embed(&mut out, "preset:", &p.serialize());
            }
            if let Some(n) = &t.plot_name {
                out += &format!("from-plot {n}\n");
            }
            if t.plot_shown {
                out += "show-plot\n";
            }
            if let Some(p) = &t.plot {
                embed(&mut out, "plot:", &p.serialize());
            }
        }
        out
    }

    /// The files of each tab, to tell two sessions of the same files apart.
    pub fn files(&self) -> Vec<Vec<PathBuf>> {
        self.tabs.iter().map(|t| t.files.clone()).collect()
    }

    /// Read `path`; a relative file path is relative to its folder.
    pub fn load(path: &Path) -> Result<Workspace, PackError> {
        let file = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| PackError {
            file: file.clone(),
            pos: None,
            msg: e.to_string(),
        })?;
        let mut ws = parse(&file, &text)?;
        if let Some(dir) = path.parent() {
            for f in ws.tabs.iter_mut().flat_map(|t| t.files.iter_mut()).filter(|f| f.is_relative()) {
                *f = dir.join(&*f);
            }
        }
        Ok(ws)
    }

    /// Write to `path` (directories are created).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::write_atomic(path, self.serialize())
    }
}

fn embed(out: &mut String, tag: &str, text: &str) {
    for l in text.lines() {
        if l.is_empty() {
            out.push_str(tag);
        } else {
            *out += &format!("{tag} {l}");
        }
        out.push('\n');
    }
}

/// Read a session file's text (`file` names it in errors).
pub fn parse(file: &str, text: &str) -> Result<Workspace, PackError> {
    // Positions are 0-based, as `PackError` shows them from 1 (R13).
    let err_at =
        |line: usize, col: usize, msg: String| PackError { file: file.to_owned(), pos: Some((line, col)), msg };
    let err = |line: usize, msg: String| err_at(line - 1, 0, msg);
    let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.strip_suffix('\r').unwrap_or(l)));
    // The header first (comments and blank lines before it are fine).
    let version = loop {
        let Some((n, l)) = lines.next() else { return Err(err(1, "empty: not a session".into())) };
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let v = l.strip_prefix("nerka-session").map(str::trim).and_then(|v| v.parse::<u32>().ok());
        break v.ok_or_else(|| err(n, "not a session: it starts with `nerka-session VERSION`".into()))?;
    };
    if version > VERSION {
        return Err(err(1, format!("made by a newer nerka (format {version}; this one reads {VERSION})")));
    }
    let mut ws = Workspace::default();
    // The tab being read, and its preset and plot lines (from their line).
    type Embedded = Option<(usize, String)>;
    let mut tab: Option<(Tab, Embedded, Embedded)> = None;
    let finish = |ws: &mut Workspace, t: Option<(Tab, Embedded, Embedded)>| {
        let Some((mut t, preset, plot)) = t else { return Ok(()) };
        // An error inside is at its own line (the embedded lines follow
        // one another from line `n`), after the tag.
        let inside = |n: usize, tag: &str, what: &str, e: PackError| {
            let (l, c) = e.pos.unwrap_or((0, 0));
            err_at(n - 1 + l, c + tag.len() + 1, format!("its {what}: {}", e.msg))
        };
        // In the current formats first (a no-op while they are those).
        let (preset_format, plot_format) = embedded_formats(version);
        let upgraded = |kind, from, n: usize, text: &str| {
            crate::bundle::upgrade(kind, from, text).map_err(|e| err(n, format!("its {kind}: {e}")))
        };
        if let Some((n, text)) = preset {
            let text = upgraded(crate::bundle::Kind::Preset, preset_format, n, &text)?;
            t.preset = Some(parse_preset(file, &text).map_err(|e| inside(n, "preset:", "preset", e))?);
        }
        if let Some((n, text)) = plot {
            let text = upgraded(crate::bundle::Kind::Plot, plot_format, n, &text)?;
            t.plot = Some(parse_plot(file, &text).map_err(|e| inside(n, "plot:", "plot", e))?);
        }
        ws.tabs.push(t);
        Ok::<(), PackError>(())
    };
    for (n, raw) in lines {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        // An embedded line keeps its own spaces after `preset: `.
        let embedded = |tag: &str| {
            let rest = raw.trim_start().strip_prefix(tag)?;
            Some(rest.strip_prefix(' ').unwrap_or(rest).to_owned())
        };
        let part = match embedded("preset:") {
            Some(l) => Some((true, l)),
            None => embedded("plot:").map(|l| (false, l)),
        };
        if let Some((is_preset, line)) = part {
            let Some((_, preset, plot)) = tab.as_mut() else {
                return Err(err(n, "a preset or plot line before `tab`".into()));
            };
            let slot = if is_preset { preset } else { plot };
            let (_, text) = slot.get_or_insert_with(|| (n, String::new()));
            text.push_str(&line);
            text.push('\n');
            continue;
        }
        let (key, value) = l.split_once(char::is_whitespace).map_or((l, ""), |(k, v)| (k, v.trim()));
        let need = |what: &str| if value.is_empty() { Err(err(n, format!("`{key}` needs {what}"))) } else { Ok(value) };
        let number = |what: &str| {
            need(what)?.parse::<u64>().ok().filter(|v| *v > 0).ok_or_else(|| err(n, format!("`{key}`: {what}, from 1")))
        };
        match (key, tab.as_mut()) {
            ("tab", _) => {
                if !value.is_empty() {
                    return Err(err(n, "`tab` takes nothing after it".into()));
                }
                finish(&mut ws, tab.take())?;
                tab = Some((Tab::default(), None, None));
            }
            ("name", None) => ws.name = Some(need("a name")?.to_owned()),
            ("front", None) => ws.front = number("a tab number")? as usize - 1,
            ("show", None) => ws.show = value.split_whitespace().map(str::to_owned).collect(),
            // A definition of the session only, written before 2026-11-29:
            // a session carries names only now (owner), so it is skipped.
            ("check" | "signal", None) => {}
            ("file", Some((t, ..))) => t.files.push(PathBuf::from(need("a path")?)),
            ("merge", Some((t, ..))) => t.merge = true,
            ("line", Some((t, ..))) => t.line = Some(number("a line number")? - 1),
            ("at", Some((t, ..))) => {
                // Exactly two numbers, both from 1 (`at 0 2 7` isn't file 2).
                let nums: Option<Vec<u64>> =
                    value.split_whitespace().map(|w| w.parse().ok().filter(|v: &u64| *v > 0)).collect();
                let Some(&[k, l]) = nums.as_deref() else {
                    return Err(err(n, "`at` needs a file number and its line, both from 1".into()));
                };
                t.at = Some((k as usize - 1, l - 1));
            }
            ("from-preset", Some((t, ..))) => t.preset_name = Some(need("a name")?.to_owned()),
            ("from-plot", Some((t, ..))) => t.plot_name = Some(need("a name")?.to_owned()),
            ("show-plot", Some((t, ..))) => t.plot_shown = true,
            ("name" | "front" | "show" | "check" | "signal", Some(_)) => {
                return Err(err(n, format!("`{key}` is the window's: before the first `tab`")));
            }
            ("file" | "merge" | "line" | "at" | "from-preset" | "from-plot" | "show-plot", None) => {
                return Err(err(n, format!("`{key}` is a tab's: after `tab`")));
            }
            _ => {
                return Err(err(
                    n,
                    format!(
                        "unknown item `{key}`: expected name, front, show, tab, file, merge, at, from-preset, \
                         preset:, from-plot, plot:"
                    ),
                ));
            }
        }
    }
    finish(&mut ws, tab.take())?;
    if ws.front >= ws.tabs.len() {
        ws.front = 0;
    }
    Ok(ws)
}

/// The folder of recent sessions: `<state>/recent`
/// ([`crate::state_dir`]).
pub fn recent_dir() -> Option<PathBuf> {
    crate::state_dir().map(|d| d.join("recent"))
}

/// A recent session, as **Open recent** lists it.
#[derive(Debug, Clone)]
pub struct Recent {
    pub path: PathBuf,
    /// When it was kept.
    pub when: std::time::SystemTime,
    pub workspace: Workspace,
}

/// The recent sessions in `dir`, newest first, and the files that didn't
/// read (their errors).
pub fn recent(dir: &Path) -> (Vec<Recent>, Vec<String>) {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(dir) else { return (out, errors) };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some(EXTENSION) {
            continue;
        }
        let when = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        match Workspace::load(&path) {
            Ok(workspace) => out.push(Recent { path, when, workspace }),
            Err(e) => errors.push(e.to_string()),
        }
    }
    // Newest first; the file name (a time) settles a tie.
    out.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| b.path.cmp(&a.path)));
    (out, errors)
}

/// Keep `ws` as the newest recent session in `dir`: in place of
/// `replace` (the session the window was restored from) and of an older
/// one with the same tabs' files; the oldest beyond [`RECENT_MAX`] go.
/// A session without tabs isn't kept. Returns the file written.
pub fn keep_recent(dir: &Path, ws: &Workspace, replace: Option<&Path>) -> std::io::Result<Option<PathBuf>> {
    if ws.tabs.is_empty() {
        return Ok(None);
    }
    // A name of its own: the time, the process, and a count within it, so
    // two kept in one millisecond don't write over each other (a test
    // keeping 18 in a row lost some on a fast machine).
    static KEPT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = KEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let path = dir.join(format!("{stamp:015}-{}-{n:06}.{EXTENSION}", std::process::id()));
    // Every log's path and filter: the user's only on Unix (R10).
    crate::private_dir(dir)?;
    crate::write_private(&path, ws.serialize())?;
    let files = ws.files();
    let (listed, _) = recent(dir);
    let mut kept = 0;
    for r in listed {
        if r.path == path {
            kept += 1;
            continue;
        }
        let same = replace.is_some_and(|p| crate::saved::is_file(p, &r.path)) || r.workspace.files() == files;
        if same || kept >= RECENT_MAX {
            let _ = std::fs::remove_file(&r.path);
        } else {
            kept += 1;
        }
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A preset or plot migration step needs a session format whose
    /// presets and plots are the new ones (review 2026-12-03).
    #[test]
    fn a_session_holds_presets_and_plots_of_the_current_formats() {
        use crate::bundle::Kind;
        assert_eq!(embedded_formats(VERSION), (Kind::Preset.format(), Kind::Plot.format()));
    }

    /// Review 2026-12-03 (correctness): `at` takes two numbers from 1, no
    /// more, none dropped.
    #[test]
    fn at_with_a_zero_or_a_third_number_is_an_error() {
        for bad in ["at 0 2 7", "at 1 2 3", "at 0 5", "at x 5"] {
            let r = parse("s", &format!("nerka-session 1\ntab\nfile a\nfile b\n{bad}\n"));
            assert!(r.is_err(), "{bad}: {:?}", r.map(|w| w.tabs[0].at));
        }
        let ws = parse("s", "nerka-session 1\ntab\nfile a\nfile b\nat 2 7\n").unwrap();
        assert_eq!(ws.tabs[0].at, Some((1, 6)));
    }

    /// A relative path is the session file's folder's: a session handed
    /// over with its logs beside it opens them.
    #[test]
    fn a_relative_path_is_relative_to_the_session_file() {
        let dir = std::env::temp_dir().join(format!("nerka-session-rel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = dir.join("ticket.nerka-session");
        let abs = if cfg!(windows) { r"C:\logs\b.log" } else { "/logs/b.log" };
        std::fs::write(&s, format!("nerka-session 1\ntab\nfile logs/a.log\nfile {abs}\n")).unwrap();
        let ws = Workspace::load(&s).unwrap();
        assert_eq!(ws.tabs[0].files, [dir.join("logs/a.log"), PathBuf::from(abs)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn sample() -> Workspace {
        let preset =
            parse_preset("t", "preset tab\nfilter auto level >= ERROR\nchecks crash\nlifecycles ecu1\n").unwrap();
        let plot = parse_plot("t", "plot speeds\nlane speed events\nlane temp y 0 120\nmarker temp 100 \"too hot\"\n")
            .unwrap();
        Workspace {
            name: Some("OTA crash".into()),
            tabs: vec![
                Tab {
                    files: vec![PathBuf::from("D:\\logs\\a b.dlt"), PathBuf::from("/x/c.dlt")],
                    merge: true,
                    at: Some((1, 1234)),
                    line: None,
                    preset: Some(preset),
                    preset_name: Some("triage".into()),
                    plot: Some(plot),
                    plot_name: Some("speeds".into()),
                    plot_shown: true,
                },
                Tab { files: vec![PathBuf::from("app.log")], ..Tab::default() },
            ],
            front: 1,
            show: vec!["signals".into(), "checks".into()],
        }
    }

    #[test]
    fn a_session_reads_back_as_written() {
        let ws = sample();
        let text = ws.serialize();
        assert!(text.starts_with("nerka-session 1\n"), "{text}");
        assert!(text.contains("\nat 2 1235\n") && text.contains("\nfront 2\n"), "{text}");
        // A session kept before 2026-12-01: its view row still reads.
        let old = parse("s", "nerka-session 1\ntab\nfile a\nline 7\n").unwrap();
        assert_eq!((old.tabs[0].line, old.tabs[0].at), (Some(6), None));
        assert!(text.contains("file D:\\logs\\a b.dlt\n"), "a path with a space, as it is: {text}");
        assert!(text.contains("preset: filter auto level >= ERROR\n") && text.contains("plot: lane speed events\n"));
        let back = parse("t", &text).unwrap();
        assert_eq!((&back.tabs, back.front, &back.show, &back.name), (&ws.tabs, ws.front, &ws.show, &ws.name));
        assert_eq!(back.serialize(), text);
        // A preset's local pack keeps its indented query lines.
        let p = parse_preset(
            "t",
            "preset tab\nnode include lit local n1\n\npack _preset\nquery n1\n    /timeout/ AND level >= ERROR\n",
        )
        .unwrap();
        let ws = Workspace {
            tabs: vec![Tab { files: vec!["a.log".into()], preset: Some(p), ..Tab::default() }],
            ..Workspace::default()
        };
        assert_eq!(parse("t", &ws.serialize()).unwrap().tabs, ws.tabs, "{}", ws.serialize());
    }

    #[test]
    fn what_a_session_file_cannot_be_is_said_with_its_line() {
        let bad = |text: &str| parse("s", text).unwrap_err();
        let e = bad("");
        assert!(e.msg.contains("not a session"), "{e}");
        let e = bad("preset x\n");
        assert!(e.msg.contains("nerka-session VERSION") && e.pos == Some((0, 0)), "{e}");
        let e = bad("nerka-session 2\n");
        assert!(e.msg.contains("newer nerka"), "{e}");
        let e = bad("nerka-session 1\nfile a.log\n");
        assert!(e.msg.contains("a tab's") && e.pos == Some((1, 0)), "{e}");
        let e = bad("nerka-session 1\ntab\nfile a.log\nname x\n");
        assert!(e.msg.contains("the window's") && e.pos == Some((3, 0)), "{e}");
        let e = bad("nerka-session 1\ntab\nline 0\n");
        assert!(e.msg.contains("from 1"), "{e}");
        let e = bad("nerka-session 1\ntab\nfile a.log\npreset: preset x\npreset: bogus line\n");
        // At the bad embedded line itself (line 5), after `preset: `.
        assert!(e.msg.starts_with("its preset") && e.pos.map(|p| p.0) == Some(4), "{e}");
        // A definition written before 2026-11-29 is skipped (names only).
        let old =
            parse("s", "nerka-session 1\ncheck a: lines x; exists\nsignal v=/v=(?<v>\\d+)/\ntab\nfile a\n").unwrap();
        assert_eq!(old.tabs.len(), 1);
        let e = bad("nerka-session 1\nwhatever\n");
        assert!(e.msg.contains("unknown item") && e.msg.contains("expected name, front"), "{e}");
        let e = bad("nerka-session 1\npreset: preset x\n");
        assert!(e.msg.contains("before `tab`"), "{e}");
        // A front beyond the tabs is the first.
        assert_eq!(parse("s", "nerka-session 1\nfront 5\ntab\nfile a\n").unwrap().front, 0);
    }

    /// Review 2026-11-29 (human, correctness): an error names its line as
    /// shown; a window name holding a line break still reads back.
    #[test]
    fn a_session_error_is_at_its_line_and_odd_names_read_back() {
        let e = parse("s", "nerka-session 1\ntab\nfile a.log\nline 0\n").unwrap_err();
        assert!(e.to_string().starts_with("s:4:1:"), "{e}");
        let ws = Workspace {
            name: Some("a\nfile x".into()),
            tabs: vec![Tab { files: vec!["a.log".into()], ..Tab::default() }],
            ..Workspace::default()
        };
        assert!(parse("t", &ws.serialize()).is_ok(), "{}", ws.serialize());
    }

    /// Review 2026-11-29 (security): recent sessions hold every log's path
    /// and filter: the user's only on Unix.
    #[cfg(unix)]
    #[test]
    fn recent_sessions_are_the_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nerka-recent-mode-{}", std::process::id())).join("recent");
        let ws =
            Workspace { tabs: vec![Tab { files: vec!["a.log".into()], ..Tab::default() }], ..Workspace::default() };
        let f = keep_recent(&dir, &ws, None).unwrap().unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&f)), (0o700, 0o600));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Two sessions kept in one millisecond are both kept (0.4.0's release
    /// run lost some on Linux: one name for both).
    #[test]
    fn sessions_kept_at_once_are_all_kept() {
        let dir = std::env::temp_dir().join(format!("nerka-recent-burst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..5 {
            let ws = Workspace {
                tabs: vec![Tab { files: vec![std::env::temp_dir().join(format!("{i}.log"))], ..Tab::default() }],
                ..Workspace::default()
            };
            keep_recent(&dir, &ws, None).unwrap();
        }
        let (list, errors) = recent(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let names: Vec<_> = list
            .iter()
            .map(|r| r.workspace.tabs[0].files[0].file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["4.log", "3.log", "2.log", "1.log", "0.log"], "every one, newest first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_sessions_keep_the_newest_once_per_files() {
        let dir = std::env::temp_dir().join(format!("nerka-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Absolute, as the window writes them (a relative one is the
        // session file's folder's).
        let tab = |f: &str| Tab { files: vec![std::env::temp_dir().join(f)], ..Tab::default() };
        let ws = |f: &str| Workspace { tabs: vec![tab(f)], ..Workspace::default() };
        let pause = || std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(keep_recent(&dir, &Workspace::default(), None).unwrap(), None, "no tabs: not kept");
        let a = keep_recent(&dir, &ws("a.log"), None).unwrap().unwrap();
        pause();
        keep_recent(&dir, &ws("b.log"), None).unwrap();
        pause();
        // The same files again: the older one goes.
        let mut again = ws("a.log");
        again.tabs[0].line = Some(7);
        keep_recent(&dir, &again, None).unwrap();
        assert!(!a.exists());
        let (list, errors) = recent(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        let names: Vec<_> = list
            .iter()
            .map(|r| r.workspace.tabs[0].files[0].file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.log", "b.log"], "newest first");
        assert_eq!(list[0].workspace.tabs[0].line, Some(7));
        // Restored from b and changed: in its place.
        pause();
        let b = list[1].path.clone();
        keep_recent(&dir, &ws("c.log"), Some(&b)).unwrap();
        assert!(!b.exists());
        assert_eq!(recent(&dir).0.len(), 2);
        // No more than RECENT_MAX.
        for i in 0..RECENT_MAX + 3 {
            keep_recent(&dir, &ws(&format!("{i}.log")), None).unwrap();
        }
        let (list, _) = recent(&dir);
        assert_eq!(list.len(), RECENT_MAX);
        assert_eq!(list[0].workspace.tabs[0].files[0], std::env::temp_dir().join(format!("{}.log", RECENT_MAX + 2)));
        // A file that doesn't read is said, the others listed.
        std::fs::write(dir.join(format!("0-0.{EXTENSION}")), "junk\n").unwrap();
        let (list, errors) = recent(&dir);
        assert_eq!((list.len(), errors.len()), (RECENT_MAX, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
