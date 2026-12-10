//! Options remembered between runs: the last search mode and checkboxes
//! the user picked become the default for new tabs; which protocols are
//! read in captures and the rules saying which datagrams are theirs; the
//! unpack cache's size limit; local time or UTC; whether tabs of several
//! files are merged by time; the colour theme.
//!
//! Stored as `key=value` lines in `<config>/nerka/prefs`. Unknown keys and
//! bad values are ignored, so an old or hand-edited file never fails.

use crate::Mode;
use crate::view::NoteMode;
use eframe::egui;
use nerka_core::MatcherOptions;
use nerka_core::saved::Reading;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchPrefs {
    /// The Filter box's mode and checkboxes.
    pub mode: Mode,
    pub options: MatcherOptions,
    /// The Search box's mode and checkboxes.
    pub search_mode: Mode,
    pub search_regex: bool,
    pub search_ignore_case: bool,
    /// UDP destination ports that carry DLT in captures (pcap, MF4).
    pub dlt_ports: Vec<u16>,
    /// UDP destination ports that carry SOME/IP in captures.
    pub someip_ports: Vec<u16>,
    /// UDP destination ports that carry syslog in captures.
    pub syslog_ports: Vec<u16>,
    /// The unpack cache's size limit (compressed MF4), in GiB.
    pub unpack_limit_gib: u64,
    /// Times shown (and typed) in this computer's local time, else UTC.
    pub local_time: bool,
    /// An MF4 start time marked as local time is read in this computer's
    /// zone, else as UTC.
    pub mf4_local_time: bool,
    /// Where bookmark notes show in the views.
    pub bookmark_notes: NoteMode,
    /// Tabs of several files that know their times interleave their lines
    /// by time (the last choice in a tab's menu).
    pub merge_by_time: bool,
    /// New tabs run their checks by themselves when something changes, or
    /// only on ▶ Run (the last choice in a tab's Checks pane; owner,
    /// 2026-11-09, U2).
    pub checks_auto: bool,
    /// Plots open in a window of their own, else docked under the views
    /// (the last ⧉ choice).
    pub plot_window: bool,
    /// The plot's own window opens maximized (as it was last left).
    pub plot_window_maximized: bool,
    /// What 🤖 AI terminal runs (`claude`, `codex`, `gemini`, …).
    pub ai_command: String,
    /// The FIBEX files loaded at every start (the Signals panel's **Load
    /// at start**; owner, 2026-11-25), unless `--fibex` gives others.
    pub fibex_autoload: bool,
    /// Those files, as they were last loaded (`fibex_file=` lines).
    pub fibex_files: Vec<String>,
    /// An agent's answers (`crate::agent::Limits`): lines when it doesn't
    /// say, lines at most, patterns when it doesn't say.
    pub ai_lines: u64,
    pub ai_most: u64,
    pub ai_top: u64,
    /// Light, dark, or as the system says (egui falls back to dark where
    /// it can't tell, as on many Linux desktops).
    pub theme: egui::ThemePreference,
    /// Rules for protocols in captures (`NAME:RULE`, as `--route` takes
    /// them): a protocol given rules uses these instead of its defaults.
    pub routes: Vec<String>,
    /// Protocols not read in captures, by name.
    pub disabled_protocols: Vec<String>,
    /// The protocol definitions in `<config>/nerka/protocols` (not saved
    /// here: read from their files at startup).
    pub protocols: Vec<nerka_core::input::proto::LoadedProtocol>,
}

impl Default for SearchPrefs {
    /// Auto mode; Text mode searches literally until "Regex" is ticked.
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            options: MatcherOptions { fixed_string: true, ..Default::default() },
            search_mode: Mode::Auto,
            search_regex: false,
            search_ignore_case: false,
            dlt_ports: nerka_core::input::capture::DEFAULT_DLT_PORTS.to_vec(),
            someip_ports: nerka_core::input::capture::DEFAULT_SOMEIP_PORTS.to_vec(),
            syslog_ports: nerka_core::input::capture::DEFAULT_SYSLOG_PORTS.to_vec(),
            unpack_limit_gib: nerka_core::input::capture::unpack::DEFAULT_UNPACK_LIMIT >> 30,
            // As DLT Viewer and Wireshark show them (owner, 2026-10-26).
            local_time: true,
            mf4_local_time: true,
            bookmark_notes: NoteMode::default(),
            merge_by_time: false,
            checks_auto: true,
            plot_window: false,
            plot_window_maximized: false,
            ai_command: "claude".into(),
            fibex_autoload: false,
            fibex_files: Vec::new(),
            ai_lines: 50,
            ai_most: 1000,
            ai_top: 30,
            theme: egui::ThemePreference::System,
            routes: Vec::new(),
            disabled_protocols: Vec::new(),
            protocols: Vec::new(),
        }
    }
}

impl SearchPrefs {
    pub fn parse(s: &str) -> Self {
        // How files are read: core's reading of these keys, as the CLI's.
        let mut p = Self::default().with_reading(&Reading::parse(s));
        for (key, value) in s.lines().filter_map(|l| l.split_once('=')) {
            let (key, v) = (key.trim(), value.trim());
            match key {
                "ai_command" => p.ai_command = v.to_owned(),
                "ai_lines" | "ai_most" | "ai_top" => {
                    if let Ok(n) = v.parse::<u64>()
                        && n > 0
                    {
                        match key {
                            "ai_lines" => p.ai_lines = n,
                            "ai_most" => p.ai_most = n,
                            _ => p.ai_top = n,
                        }
                    }
                }
                "bookmark_notes" => p.bookmark_notes = NoteMode::parse(v).unwrap_or(p.bookmark_notes),
                "theme" => p.theme = parse_theme(v).unwrap_or(p.theme),
                "mode" | "search_mode" => {
                    let mode = match v {
                        "auto" => Mode::Auto,
                        "text" => Mode::Text,
                        "query" => Mode::Query,
                        _ => continue,
                    };
                    if key == "mode" {
                        p.mode = mode;
                    } else {
                        p.search_mode = mode;
                    }
                }
                _ => {
                    let flag = match v {
                        "true" => true,
                        "false" => false,
                        _ => continue,
                    };
                    match key {
                        "regex" => p.options.fixed_string = !flag,
                        "ignore_case" => p.options.case_insensitive = flag,
                        "invert" => p.options.invert = flag,
                        "search_regex" => p.search_regex = flag,
                        "search_ignore_case" => p.search_ignore_case = flag,
                        "checks_auto" => p.checks_auto = flag,
                        "plot_window" => p.plot_window = flag,
                        "plot_window_maximized" => p.plot_window_maximized = flag,
                        _ => {}
                    }
                }
            }
        }
        p
    }

    /// These prefs with how files are read as `r` says (what it doesn't
    /// set stays).
    fn with_reading(mut self, r: &Reading) -> Self {
        for (saved, ports) in [
            (&r.dlt_ports, &mut self.dlt_ports),
            (&r.someip_ports, &mut self.someip_ports),
            (&r.syslog_ports, &mut self.syslog_ports),
        ] {
            if let Some(p) = saved {
                ports.clone_from(p);
            }
        }
        self.routes = r.routes.iter().map(|r| format!("{}:{}", r.protocol, r.rule)).collect();
        self.disabled_protocols.clone_from(&r.disabled);
        self.unpack_limit_gib = r.unpack_limit.map_or(self.unpack_limit_gib, |b| b >> 30);
        self.local_time = r.local_time.unwrap_or(self.local_time);
        self.mf4_local_time = r.mf4_local_time.unwrap_or(self.mf4_local_time);
        self.merge_by_time = r.merge_by_time.unwrap_or(self.merge_by_time);
        self.fibex_autoload = r.fibex_autoload.unwrap_or(self.fibex_autoload);
        self.fibex_files = r.fibex_files.iter().map(|f| f.display().to_string()).collect();
        self
    }

    /// How files are read, as these prefs say (what [`Self::serialize`]
    /// writes and the CLI reads back).
    fn reading(&self) -> Reading {
        Reading {
            dlt_ports: Some(self.dlt_ports.clone()),
            someip_ports: Some(self.someip_ports.clone()),
            syslog_ports: Some(self.syslog_ports.clone()),
            routes: self.routes.iter().filter_map(|r| r.parse().ok()).collect(),
            disabled: self.disabled_protocols.clone(),
            mf4_local_time: Some(self.mf4_local_time),
            unpack_limit: Some(self.unpack_limit_gib << 30),
            fibex_autoload: Some(self.fibex_autoload),
            fibex_files: self.fibex_files.iter().map(std::path::PathBuf::from).collect(),
            local_time: Some(self.local_time),
            merge_by_time: Some(self.merge_by_time),
        }
    }

    pub fn serialize(&self) -> String {
        let name = |m: Mode| match m {
            Mode::Auto => "auto",
            Mode::Text => "text",
            Mode::Query => "query",
        };
        let mut out = format!(
            "mode={}\nregex={}\nignore_case={}\ninvert={}\nsearch_mode={}\nsearch_regex={}\nsearch_ignore_case={}\ndlt_ports={}\nsomeip_ports={}\nsyslog_ports={}\nunpack_limit_gib={}\nlocal_time={}\nmf4_local_time={}\nbookmark_notes={}\nmerge_by_time={}\n",
            name(self.mode),
            !self.options.fixed_string,
            self.options.case_insensitive,
            self.options.invert,
            name(self.search_mode),
            self.search_regex,
            self.search_ignore_case,
            ports_text(&self.dlt_ports),
            ports_text(&self.someip_ports),
            ports_text(&self.syslog_ports),
            self.unpack_limit_gib,
            self.local_time,
            self.mf4_local_time,
            self.bookmark_notes.key(),
            self.merge_by_time
        );
        out.push_str(&format!("checks_auto={}\n", self.checks_auto));
        out.push_str(&format!("plot_window={}\n", self.plot_window));
        out.push_str(&format!("plot_window_maximized={}\n", self.plot_window_maximized));
        out.push_str(&format!("theme={}\n", theme_key(self.theme)));
        out.push_str(&format!("ai_command={}\n", self.ai_command.replace(['\n', '\r'], " ")));
        out.push_str(&format!("ai_lines={}\nai_most={}\nai_top={}\n", self.ai_lines, self.ai_most, self.ai_top));
        for r in &self.routes {
            out.push_str(&format!("route={r}\n"));
        }
        out.push_str(&format!("fibex_autoload={}\n", self.fibex_autoload));
        for f in &self.fibex_files {
            out.push_str(&format!("fibex_file={}\n", f.replace(['\n', '\r'], " ")));
        }
        out.push_str(&format!("disabled_protocols={}\n", self.disabled_protocols.join(" ")));
        out
    }

    /// How captures are opened with these prefs.
    pub fn open_options(&self) -> nerka_core::OpenOptions {
        let mut o = self.reading().open_options();
        o.capture.protocols = self.protocols.clone();
        o.profiles = crate::profiles::current();
        o
    }

    /// A missing file means defaults.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(Self::parse(&s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
}

fn theme_key(t: egui::ThemePreference) -> &'static str {
    match t {
        egui::ThemePreference::System => "system",
        egui::ThemePreference::Light => "light",
        egui::ThemePreference::Dark => "dark",
    }
}

fn parse_theme(s: &str) -> Option<egui::ThemePreference> {
    [egui::ThemePreference::System, egui::ThemePreference::Light, egui::ThemePreference::Dark]
        .into_iter()
        .find(|&t| theme_key(t) == s)
}

pub use nerka_core::saved::parse_gib;

pub fn ports_text(ports: &[u16]) -> String {
    ports.iter().map(u16::to_string).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command line reads how files are read from this file
    /// (`nerka_core::saved::Reading`): what Settings saves, it finds.
    #[test]
    fn the_command_line_reads_what_settings_saves() {
        let p = SearchPrefs {
            dlt_ports: vec![3490, 40000],
            someip_ports: vec![30501],
            syslog_ports: vec![1514],
            routes: vec!["DLT:port=3492,src=10.0.0.0/8".into()],
            disabled_protocols: vec!["syslog".into()],
            mf4_local_time: false,
            unpack_limit_gib: 3,
            fibex_autoload: true,
            fibex_files: vec!["ecu1.xml".into()],
            ..SearchPrefs::default()
        };
        let r = nerka_core::saved::Reading::parse(&p.serialize());
        assert_eq!(r.dlt_ports.as_ref(), Some(&p.dlt_ports));
        assert_eq!(r.someip_ports.as_ref(), Some(&p.someip_ports));
        assert_eq!(r.syslog_ports.as_ref(), Some(&p.syslog_ports));
        assert_eq!(r.routes.len(), 1);
        assert_eq!(r.disabled, p.disabled_protocols);
        assert_eq!((r.mf4_local_time, r.unpack_limit), (Some(false), Some(3 << 30)));
        assert_eq!(r.fibex_at_start(), [std::path::PathBuf::from("ecu1.xml")]);
        assert_eq!(r, p.reading(), "read back as written");
        assert_eq!((r.local_time, r.merge_by_time), (Some(p.local_time), Some(p.merge_by_time)));
        let other = SearchPrefs { local_time: false, merge_by_time: true, ..SearchPrefs::default() };
        let r = nerka_core::saved::Reading::parse(&other.serialize());
        assert_eq!((r.local_time, r.merge_by_time), (Some(false), Some(true)));
    }

    #[test]
    fn round_trip() {
        let p = SearchPrefs {
            mode: Mode::Query,
            options: MatcherOptions { fixed_string: false, case_insensitive: true, invert: true },
            search_mode: Mode::Text,
            search_regex: true,
            search_ignore_case: true,
            dlt_ports: vec![3490, 3489],
            someip_ports: vec![30490, 30501],
            syslog_ports: vec![514, 1514],
            unpack_limit_gib: 20,
            local_time: false,
            mf4_local_time: false,
            bookmark_notes: NoteMode::Column,
            merge_by_time: true,
            checks_auto: false,
            plot_window: true,
            plot_window_maximized: true,
            ai_command: "codex --full-auto".into(),
            fibex_autoload: true,
            fibex_files: vec!["D:/fibex/ecu1.xml".into(), "/home/u/ecu 2.xml".into()],
            ai_lines: 80,
            ai_most: 2000,
            ai_top: 40,
            theme: egui::ThemePreference::Light,
            routes: vec!["DLT:port=3490,vlan=5".into()],
            disabled_protocols: vec!["syslog".into()],
            protocols: Vec::new(),
        };
        assert_eq!(SearchPrefs::parse(&p.serialize()), p);
        assert_eq!(SearchPrefs::parse(&SearchPrefs::default().serialize()), SearchPrefs::default());
    }

    #[test]
    fn bad_input_falls_back_to_defaults() {
        assert_eq!(SearchPrefs::parse(""), SearchPrefs::default());
        let p = SearchPrefs::parse("mode=weird\nregex=maybe\nfoo=true\nignore_case = true\n");
        assert_eq!(p.mode, Mode::Auto);
        assert!(p.options.fixed_string);
        assert!(p.options.case_insensitive);
        assert_eq!(p.dlt_ports, [3490]);
        assert_eq!(SearchPrefs::parse("bookmark_notes=sideways\n").bookmark_notes, NoteMode::LineBefore);
        assert_eq!(SearchPrefs::parse("bookmark_notes=end\n").bookmark_notes, NoteMode::EndOfLine);
        // Bad ports keep the default.
        assert_eq!(SearchPrefs::parse("dlt_ports=3490 x\n").dlt_ports, [3490]);
        assert_eq!(SearchPrefs::parse("dlt_ports=13400, 3489\n").dlt_ports, [13400, 3489]);
        assert_eq!(nerka_core::saved::parse_ports(""), None);
        assert_eq!(nerka_core::saved::parse_ports("0"), None);
        assert_eq!(nerka_core::saved::parse_ports("70000"), None);
        assert_eq!(SearchPrefs::parse("unpack_limit_gib=0\n").unpack_limit_gib, 8);
        assert_eq!(SearchPrefs::parse("unpack_limit_gib= 2\n").unpack_limit_gib, 2);
        assert_eq!(SearchPrefs::parse("theme=dark\n").theme, egui::ThemePreference::Dark);
        assert_eq!(SearchPrefs::parse("theme=purple\n").theme, egui::ThemePreference::System);
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;

    #[test]
    fn protocol_settings_are_saved_and_read_back() {
        let p = SearchPrefs {
            routes: vec!["DLTK:port=3491,src=10.0.0.0/8".into(), "DLT:vlan=5".into()],
            disabled_protocols: vec!["syslog".into(), "SOMEIP".into()],
            ..SearchPrefs::default()
        };
        let back = SearchPrefs::parse(&p.serialize());
        assert_eq!((back.routes, back.disabled_protocols), (p.routes, p.disabled_protocols));
        // A bad rule in the file is left out; the rest is read.
        let back = SearchPrefs::parse("route=DLT:3490\nroute=DLT:port=x\nroute=nothing\n");
        assert_eq!(back.routes, ["DLT:3490"]);
        let o = SearchPrefs::parse("route=DLT:3490,vlan=5\ndisabled_protocols=syslog\n").open_options();
        assert_eq!((o.capture.routes.len(), o.capture.disabled.as_slice()), (1, ["syslog".to_owned()].as_slice()));
    }
}
