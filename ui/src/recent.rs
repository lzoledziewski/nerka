//! Sessions in the window (`nerka_core::workspace`, design
//! `docs/dev/workspaces.md`): a window is kept as a recent session when it
//! closes, and **🕘 Recent** (in the top bar, and in a window without
//! tabs) or `nerka-gui --restore` brings one back: its tabs with their
//! files, selection, boxes, checks and lifecycles, plot and line.

use crate::{App, console, plot};
use eframe::egui;
use nerka_core::workspace::{self, Workspace};
use std::path::{Path, PathBuf};

impl App {
    /// This window as a session.
    pub(crate) fn workspace(&self) -> Workspace {
        // A tab's preset names the saved ones only (not `--check` and such).
        let saved = (self.checks_to_save(), self.signals_to_save());
        let tabs = self
            .tabs
            .iter()
            .map(|t| {
                let p = plot::lock(&t.plot);
                // The line as its file's (R4): it holds when a file is gone
                // or the files come in another order.
                let at = match &t.file {
                    Some(f) => Some(nerka_core::agent::locator(&**f)(t.current_line())),
                    None => {
                        t.reopen_file.as_ref().and_then(|(p, l)| t.paths.iter().position(|q| q == p).map(|k| (k, *l)))
                    }
                };
                workspace::Tab {
                    files: t.paths.clone(),
                    merge: t.merge,
                    at,
                    line: if at.is_none() && t.file.is_none() { t.reopen_at } else { None },
                    preset: Some(t.to_preset("tab", &saved.0, &saved.1)),
                    preset_name: t.preset.clone(),
                    plot: (!p.plotted.is_empty()).then(|| p.layout(p.name.as_deref().unwrap_or("tab"))),
                    plot_name: p.name.clone(),
                    // The window's (`show plot`), not a tab's.
                    plot_shown: false,
                }
            })
            .collect();
        let show = [
            (self.show_bookmarks, "bookmarks"),
            (self.show_signals, "signals"),
            (self.show_checks, "checks"),
            (self.show_library, "library"),
            (self.show_plot || self.tabs.get(self.active).is_some_and(|t| plot::lock(&t.plot).shown), "plot"),
        ];
        Workspace {
            name: self.window_name.clone(),
            tabs,
            front: self.active,
            show: show.iter().filter(|(on, _)| *on).map(|(_, n)| (*n).to_owned()).collect(),
        }
    }

    /// Open `ws`'s tabs here (after the ones open). A file that is gone is
    /// said in the Cannot open window and left out (an
    /// error, no Locate…); a tab already open with the same files is left
    /// as it is. `from`: the recent session this is, replaced when this
    /// window closes.
    pub(crate) fn restore(&mut self, ctx: &egui::Context, ws: Workspace, from: Option<PathBuf>) {
        // Checks, lifecycles and signals are the saved ones: a session names
        // them only (owner, 2026-11-29).
        if self.window_name.is_none() {
            self.window_name = ws.name;
        }
        for panel in &ws.show {
            match panel.as_str() {
                "bookmarks" => self.show_bookmarks = true,
                "signals" => self.show_signals = true,
                "checks" => self.show_checks = true,
                "library" => self.show_library = true,
                _ => {}
            }
        }
        // The plot is the window's (`show plot`); a session kept before
        // 2026-11-30 said it per tab (`show-plot`).
        let plot = ws.show.iter().any(|s| s == "plot") || ws.tabs.iter().any(|t| t.plot_shown);
        let merge_pref = self.prefs.merge_by_time;
        let mut front = None;
        for (i, t) in ws.tabs.into_iter().enumerate() {
            let at_file = t.at.and_then(|(k, l)| t.files.get(k).cloned().map(|p| (p, l)));
            let (files, gone): (Vec<PathBuf>, Vec<PathBuf>) = t.files.into_iter().partition(|p| p.exists());
            for p in gone {
                self.open_errors.push(format!("{}: not found (a file of the restored session)", p.display()));
            }
            if files.is_empty() {
                continue;
            }
            let before = self.tabs.len();
            self.prefs.merge_by_time = t.merge;
            self.open_files(ctx, files);
            if i == ws.front {
                front = Some(self.active);
            }
            if self.tabs.len() == before {
                continue;
            }
            let given = self.given_names();
            let Some(tab) = self.tabs.get_mut(self.active) else { continue };
            if let Some(p) = &t.preset {
                tab.use_preset(ctx, &self.library, p, &self.saved_checks.items, &self.saved_signals.items, &given);
            }
            tab.preset = t.preset_name.filter(|n| self.presets.find(n).is_some());
            {
                let mut p = plot::lock(&tab.plot);
                if let Some(layout) = &t.plot {
                    p.apply(layout);
                }
                p.name = t.plot_name.filter(|n| self.plots.entries.iter().any(|e| e.layout.name == *n));
                p.shown = plot;
            }
            // One file sorted by time: sorted again (opening sorts several
            // files only, by the window's choice).
            if t.merge && !tab.merge && tab.paths.len() == 1 {
                tab.merge = true;
                let (prefs, fibex) = (self.prefs.clone(), self.fibex.clone());
                tab.reopen(ctx, &prefs, fibex);
                tab.reopen_at = None;
            }
            match at_file.filter(|(p, _)| p.exists()) {
                Some(at) => tab.reopen_file = Some(at),
                // A session kept before 2026-12-01: a row of the view.
                None => {
                    tab.reopen_select = t.line.is_some();
                    tab.reopen_at = t.line;
                }
            }
        }
        self.prefs.merge_by_time = merge_pref;
        if let Some(i) = front.or_else(|| self.tabs.len().checked_sub(1)) {
            self.active = i;
        }
        self.restored_from = from;
    }

    /// The window closes: keep it as the newest recent session (none for
    /// `--screenshot`, or without tabs), once.
    pub(crate) fn keep_on_close(&mut self, ctx: &egui::Context) {
        if self.no_recent || self.kept_on_close || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        self.kept_on_close = true;
        let Some(dir) = workspace::recent_dir() else { return };
        if let Err(e) = workspace::keep_recent(&dir, &self.workspace(), self.restored_from.as_deref()) {
            console::error(&format!("nerka-gui: could not keep the session in {}: {e}\n", dir.display()));
        }
    }

    /// Read the recent sessions again.
    pub(crate) fn load_recent(&mut self) {
        self.recent = workspace::recent_dir().map(|d| workspace::recent(&d).0).unwrap_or_default();
    }

    /// `--restore`: the newest recent session. What went wrong, also for
    /// the terminal (review 2026-11-29 R14: said in the window only).
    pub(crate) fn restore_last(&mut self, ctx: &egui::Context) -> Result<(), String> {
        match self.recent.first().cloned() {
            Some(r) => {
                self.restore(ctx, r.workspace, Some(r.path));
                Ok(())
            }
            None => {
                self.status = "No recent session to restore: a window is kept when it closes".into();
                Err(self.status.clone())
            }
        }
    }

    /// `--session FILE`, or a recent session picked here; what went wrong
    /// as [`Self::restore_last`].
    pub(crate) fn restore_file(&mut self, ctx: &egui::Context, path: PathBuf) -> Result<(), String> {
        match Workspace::load(&path) {
            Ok(ws) => {
                self.restore(ctx, ws, Some(path));
                Ok(())
            }
            Err(e) => {
                let e = format!("Session {e}");
                self.open_errors.push(e.clone());
                Err(e)
            }
        }
    }

    /// A recent session picked: here if no tab is open, else in a new
    /// window (one session per window).
    pub(crate) fn open_recent(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.tabs.is_empty() {
            // Said in the window.
            let _ = self.restore_file(ctx, path);
            return;
        }
        let started = std::env::current_exe().and_then(|exe| {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--new-window").arg("--session").arg(&path);
            for p in &self.pack_paths {
                cmd.arg("--pack").arg(p);
            }
            cmd.spawn().map(|_| ())
        });
        if let Err(e) = started {
            self.status = format!("Could not open a new window: {e}");
        }
    }

    /// The recent sessions as buttons; the one clicked.
    pub(crate) fn recent_list(&self, ui: &mut egui::Ui) -> Option<PathBuf> {
        if self.recent.is_empty() {
            ui.weak("No recent sessions: a window is kept here when it closes");
            return None;
        }
        let now = std::time::SystemTime::now();
        let mut chosen = None;
        for r in &self.recent {
            let text = format!("{}  ·  {}", label(&r.workspace), ago(now, r.when));
            if ui.button(text).on_hover_text(files_text(&r.workspace)).clicked() {
                chosen = Some(r.path.clone());
            }
        }
        chosen
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A session in a line: its name, then each tab as the tab bar names it.
pub(crate) fn label(ws: &Workspace) -> String {
    let tabs: Vec<String> = ws
        .tabs
        .iter()
        .filter_map(|t| {
            let first = t.files.first()?;
            Some(match t.files.len() {
                1 => file_name(first),
                n => format!("{} + {}", file_name(first), n - 1),
            })
        })
        .collect();
    let shown = match tabs.len() {
        0..=3 => tabs.join(", "),
        n => format!("{}, … ({n} tabs)", tabs[..2].join(", ")),
    };
    match ws.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("{n}: {shown}"),
        None => shown,
    }
}

/// Every tab's files (hover text).
fn files_text(ws: &Workspace) -> String {
    let tabs: Vec<String> = ws
        .tabs
        .iter()
        .map(|t| t.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("\n  + "))
        .collect();
    tabs.join("\n")
}

/// How long ago, roughly.
pub(crate) fn ago(now: std::time::SystemTime, when: std::time::SystemTime) -> String {
    let s = now.duration_since(when).unwrap_or_default().as_secs();
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn settle(app: &mut App, ctx: &egui::Context) {
        for _ in 0..500 {
            app.poll_jobs(ctx);
            if app.tabs.iter().all(|t| !t.is_busy()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("jobs still running");
    }

    /// A window kept as a session comes back in another: its tabs, files,
    /// filter, checks and lifecycles on, plot and current line; the
    /// session's own checks and signals; a file that is gone is said and
    /// the rest opens.
    #[test]
    fn a_window_comes_back_as_it_was() {
        let dir = std::env::temp_dir().join(format!("nerka-gui-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, gone) = (dir.join("a.log"), dir.join("b.log"), dir.join("gone.log"));
        let log: String = (0..200)
            .map(|i| {
                format!("2026-11-07 10:00:{:02}.{i:03} [{}] step {i} v={i}\n", i % 60, ["INFO", "WARN", "ERROR"][i % 3])
            })
            .collect();
        std::fs::write(&a, &log).unwrap();
        std::fs::write(&b, &log).unwrap();
        std::fs::write(&gone, &log).unwrap();
        let ctx = egui::Context::default();
        let spec = |s: &str| nerka_core::check::CheckDef::parse_spec(s).unwrap();
        let signal = |s: &str| nerka_core::SignalDef::parse_spec(s).unwrap();

        let mut one = App::default();
        one.saved_checks.items.set(spec("errs: lines level >= ERROR; exists"));
        one.saved_checks.items.set(spec("warns: lines level == WARN; exists"));
        one.add_session_check(spec("mine: lines raw ~ /step 1/; exists"));
        one.add_session_signal(signal(r"v=/v=(?<v>\d+)/"));
        one.show_checks = true;
        one.open_files(&ctx, vec![a.clone()]);
        one.open_files(&ctx, vec![b.clone(), gone.clone()]);
        settle(&mut one, &ctx);
        assert_eq!(one.tabs.len(), 2);
        {
            let t = &mut one.tabs[0];
            t.set_filter("query", "level >= WARN");
            t.start_search(&ctx);
            let on = t.checks_on(&one.saved_checks.items);
            on.remove("errs");
            plot::lock(&t.plot).toggle("v");
        }
        settle(&mut one, &ctx);
        one.tabs[0].main_view.selected = Some(one.tabs[0].row_of_line(41));
        one.active = 1;
        let ws = one.workspace();
        let text = ws.serialize();
        // Names only (owner, 2026-11-29): no definition; the saved ones'
        // only, not the command line's `--check` / `--signal` (R9).
        assert!(!text.contains("\ncheck ") && !text.contains("\nsignal ") && text.contains("checks warns\n"), "{text}");
        assert!(text.contains("show checks") && text.contains("front 2"), "{text}");

        std::fs::remove_file(&gone).unwrap();
        let ws = nerka_core::workspace::parse("s", &text).unwrap();
        let mut two = App::default();
        two.saved_checks.items.set(spec("errs: lines level >= ERROR; exists"));
        two.saved_checks.items.set(spec("warns: lines level == WARN; exists"));
        let from = dir.join("from.nerka-session");
        two.restore(&ctx, ws, Some(from.clone()));
        settle(&mut two, &ctx);
        settle(&mut two, &ctx);
        assert_eq!(two.tabs.len(), 2);
        assert_eq!((two.active, two.show_checks, two.restored_from.as_ref()), (1, true, Some(&from)));
        // The other window's `--check mine` isn't here: only saved ones come back.
        assert!(two.saved_checks.items.get("mine").is_none() && two.saved_checks.session.0.is_empty());
        let t = &two.tabs[0];
        assert_eq!(t.paths, vec![a.clone()]);
        assert_eq!(t.pattern, "level >= WARN");
        assert_eq!(t.current_line(), 41);
        let on = t.checks_on.as_ref().expect("the preset's checks");
        assert!(on.contains("warns") && !on.contains("mine") && !on.contains("errs"), "{on:?}");
        assert_eq!(plot::lock(&t.plot).plotted, ["v"]);
        assert_eq!(two.tabs[1].paths, vec![b.clone()], "the rest of a tab opens");
        assert!(
            two.open_errors.iter().any(|e| e.contains("gone.log") && e.contains("not found")),
            "{:?}",
            two.open_errors
        );
        // Kept again: the same line, filter and tabs.
        let again = two.workspace().serialize();
        assert!(again.contains("at 1 42\n") && again.contains("filter query level >= WARN"), "{again}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_recent_session_is_named_by_its_tabs() {
        let tab = |f: &[&str]| workspace::Tab { files: f.iter().map(PathBuf::from).collect(), ..Default::default() };
        let mut ws =
            Workspace { tabs: vec![tab(&["/a/ecu1.dlt", "/a/ecu2.dlt"]), tab(&["app.log"])], ..Default::default() };
        assert_eq!(label(&ws), "ecu1.dlt + 1, app.log");
        ws.name = Some("OTA crash".into());
        ws.tabs.extend([tab(&["c.log"]), tab(&["d.log"])]);
        assert_eq!(label(&ws), "OTA crash: ecu1.dlt + 1, app.log, … (4 tabs)");
        let t = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let at = |s: u64| ago(t + Duration::from_secs(s), t);
        assert_eq!(
            [at(5), at(120), at(7200), at(90_000), at(400_000)],
            ["just now", "2 min ago", "2 h ago", "yesterday", "4 days ago"]
        );
    }

    /// A tab's line is its file's line (review 2026-11-29): a tab of two
    /// files whose first is gone comes back on the same line of the other.
    #[test]
    fn a_restored_tab_keeps_its_files_line_when_a_file_is_gone() {
        let dir = std::env::temp_dir().join(format!("nerka-gui-session-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.log"), dir.join("b.log"));
        let log = |h: u32, tag: &str| {
            (0..50)
                .map(|i| {
                    format!(
                        "2026-11-07 {h:02}:00:{i:02}.000 [INFO] {tag} {i}
"
                    )
                })
                .collect::<String>()
        };
        std::fs::write(&a, log(10, "a")).unwrap();
        std::fs::write(&b, log(11, "b")).unwrap();
        let ctx = egui::Context::default();
        let mut one = App::default();
        one.open_files(&ctx, vec![a.clone(), b.clone()]);
        settle(&mut one, &ctx);
        assert_eq!(one.tabs[0].paths, vec![a.clone(), b.clone()]);
        // b's line 10: row 59 of the view.
        one.tabs[0].main_view.selected = Some(59);
        let text = one.workspace().serialize();
        println!("{text}");
        std::fs::remove_file(&a).unwrap();
        let mut two = App::default();
        two.restore(&ctx, nerka_core::workspace::parse("s", &text).unwrap(), None);
        settle(&mut two, &ctx);
        settle(&mut two, &ctx);
        let t = &two.tabs[0];
        let shown = t.file.as_ref().unwrap().line_text(t.current_line()).unwrap().into_owned();
        println!("restored on: {shown}");
        assert_eq!(shown, "2026-11-07 11:00:09.000 [INFO] b 9");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A preset's checks in the window as in `summary --preset`: a
    /// `--check` stays on (features.md, "A preset's checks and lifecycles").
    #[test]
    fn a_preset_leaves_a_check_of_the_command_line_on() {
        let dir = std::env::temp_dir().join(format!("nerka-gui-preset-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.log");
        std::fs::write(
            &a,
            "2026-11-07 10:00:00.000 [ERROR] step 1
",
        )
        .unwrap();
        let ctx = egui::Context::default();
        let spec = |s: &str| nerka_core::check::CheckDef::parse_spec(s).unwrap();
        let mut app = App::default();
        app.saved_checks.items.set(spec("errs: lines level >= ERROR; exists"));
        app.add_session_check(spec("mine: lines raw ~ /step 1/; exists"));
        app.open_files(&ctx, vec![a.clone()]);
        settle(&mut app, &ctx);
        let p = nerka_core::preset::parse_preset(
            "t",
            "preset triage
filter query level >= WARN
checks errs
lifecycles
",
        )
        .unwrap();
        let (lib, checks, sigs) =
            (app.library.clone(), app.saved_checks.items.clone(), app.saved_signals.items.clone());
        let given = app.given_names();
        app.tabs[0].use_preset(&ctx, &lib, &p, &checks, &sigs, &given);
        let on = app.tabs[0].checks_on.clone().unwrap();
        println!("on in the tab: {on:?}");
        assert!(on.contains("mine"), "a --check stays, as in summary --preset");
        // A preset made here names the saved ones only, and has no line
        // for a kind with nothing saved (0.3.1 can't read one; an empty
        // one switched off whatever was made later).
        let p = app.tabs[0].to_preset("made", &app.checks_to_save(), &app.signals_to_save());
        assert_eq!(p.checks, Some(vec!["errs".to_owned()]));
        assert_eq!((&p.lifecycles, &p.signals), (&None, &None));
        let text = p.serialize();
        assert!(!text.contains("lifecycles") && !text.contains("signals"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 2026-11-29 (correctness): one file sorted by time comes back
    /// sorted, on the same line.
    #[test]
    fn a_restored_tab_of_one_file_sorted_by_time_is_sorted_again() {
        let dir = std::env::temp_dir().join(format!("nerka-gui-session-sorted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let back = dir.join("back.log");
        let log: String =
            (0..100).rev().map(|i| format!("2026-01-01 00:{:02}:{:02}.000 INFO step {i}\n", i / 60, i % 60)).collect();
        std::fs::write(&back, &log).unwrap();
        let text = format!("nerka-session 1\ntab\nfile {}\nmerge\nline 30\n", back.display());
        let mut app = App::default();
        app.restore(&ctx, nerka_core::workspace::parse("s", &text).unwrap(), None);
        settle(&mut app, &ctx);
        let t = &app.tabs[0];
        assert!(t.merge && t.file.as_ref().unwrap().reordered().is_some(), "sorted again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
