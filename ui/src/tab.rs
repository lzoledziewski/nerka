use crate::*;

/// One open file (or several, one after another or merged by time) with
/// its own filter, view positions and bookmarks.
pub(crate) struct Tab {
    /// The first file.
    pub(crate) path: PathBuf,
    /// Every file, in order (one for a plain tab).
    pub(crate) paths: Vec<PathBuf>,
    /// `(first line, line count)` of each file in the view, once loaded.
    pub(crate) part_files: Vec<(LineNo, LineNo)>,
    /// The files turned out to be of different kinds: why. The app then
    /// opens them as separate tabs.
    pub(crate) mixed: Option<String>,
    /// The files couldn't be opened: why. The tab is closed and the app
    /// shows it (`App::open_errors`).
    pub(crate) open_error: Option<String>,
    /// The filter failed (every line is shown): why, kept in the status
    /// while a search over those lines reports (it overwrote it).
    pub(crate) filter_failed: Option<String>,
    /// Said first in the status once the file is read: why it was opened
    /// as a tab of its own (its "Indexed …" replaced the reason before).
    pub(crate) load_note: Option<String>,
    pub(crate) file: Option<Arc<dyn LogSource>>,
    /// The file's protocols and what reading it dropped, once it is read
    /// (review 2026-11-09, R3: counted, never said).
    pub(crate) info: nerka_core::SourceInfo,
    /// The list of what its files couldn't be read (⚠ in the top bar).
    pub(crate) skips_ui: skips::SkipsUi,
    /// The files being read, and their paths in the order read.
    pub(crate) loading: Option<Job<Opened>>,
    /// The lines the filter keeps (all lines without a filter).
    pub(crate) main_view: ViewState,
    /// The search hits.
    pub(crate) hits_view: ViewState,
    pub(crate) columns: Columns,

    pub(crate) mode: Mode,
    /// The mode last picked in the Filter box's list: the one remembered
    /// for new tabs. A mode set for the box (a selection, 🔍, the history,
    /// "Search as text instead") isn't the user's choice of a default.
    pub(crate) picked_mode: Mode,
    pub(crate) pattern: String,
    pub(crate) options: MatcherOptions,
    /// The filter, the search and the line colours over the file, and
    /// what they depend on (core: what runs again when what changes).
    pub(crate) session: Session,
    /// The session's tasks running: one per stage, with its ticket.
    pub(crate) stage_jobs: Vec<(Stage, u64, Job<Output>)>,

    /// The library expansion the Filter box holds, while its text is
    /// unchanged: shown grouped, with chips.
    pub(crate) filter_exp: Option<Arc<Applied>>,
    /// The Selection pane's queries.
    pub(crate) picks: Picks,
    /// The preset last used or made in this tab.
    pub(crate) preset: Option<String>,
    /// The selection as last expanded, for line colours: they follow the
    /// selection, not the Filter box text, so editing the box keeps them.
    pub(crate) colors_exp: Option<Arc<Applied>>,
    /// Whole-line colours of the filter queries switched on in `picks`:
    /// the names and colours of what the session colours by (set), and of
    /// its colours shown (shown).
    pub(crate) colors_set: Option<Arc<ActiveSearch>>,
    pub(crate) colors_shown: Option<Arc<ActiveSearch>>,
    pub(crate) search: SearchBox,
    /// ↑ / ↓ in the Filter box.
    pub(crate) filter_recall: recall::Recall,
    /// The chips under the Filter and Search boxes are unfolded (one line
    /// per query with its text).
    pub(crate) chips_open: bool,
    pub(crate) filter_preview: PreviewCache,

    pub(crate) bookmarks: Bookmarks,
    /// The bookmarks as the sidecars had them when last read or saved, and
    /// the sidecars' stamp then: another program (`nerka marks --add`, an
    /// agent) may write them meanwhile, and its changes are merged in.
    pub(crate) marks_base: Bookmarks,
    pub(crate) marks_stamp: Option<sync::Stamp>,
    /// The bookmarks changed since the last frame: what uses them runs again.
    pub(crate) marks_changed: bool,
    /// Where bookmark notes show in the views (the app's setting).
    pub(crate) notes: NoteMode,
    /// Signals shown in both views above the lines that carry them, by
    /// name, in the order picked (their menu's **Show signals**; owner).
    pub(crate) shown_signals: Vec<String>,
    /// Bookmarks whose line is unfolded in the panel.
    pub(crate) marks_open: std::collections::HashSet<LineNo>,
    /// A bookmark's name being typed in the panel; set when the field
    /// loses focus (so it can be emptied and retyped).
    pub(crate) mark_rename: Option<(LineNo, String)>,
    /// The line shown whole in the line window (Enter), if open.
    pub(crate) detail: Option<LineDetail>,
    /// The tab's signals (`@name` in its queries), the generation that
    /// changes with them, and their panel.
    pub(crate) signals: Signals,
    pub(crate) signals_gen: u64,
    pub(crate) signals_ui: signals::SignalsUi,
    /// Collects the signals' events for the panel (the engine keeps them
    /// with each definition).
    pub(crate) signals_job: Option<Job<()>>,
    /// The Checks pane's state, the checks' results on this tab's file, the
    /// job running them and what they ran with.
    pub(crate) checks_ui: checks::ChecksUi,
    /// The Patterns window (experimental) and its last result.
    pub(crate) patterns: patterns::PatternsUi,
    pub(crate) check_results: Vec<(String, checks::Outcome)>,
    /// The job, and the generation of `own_signals` it ran with.
    pub(crate) checks_job: Option<(Job<nerka_core::check::CheckRun>, u64)>,
    pub(crate) checks_key: Option<(usize, u64, u64, String, String)>,
    /// What the tab's own signals were last built as (the file, and
    /// `Signals::fingerprint`): built again the same, nothing changes.
    pub(crate) own_fp: Option<(usize, String)>,
    /// The checks on in this tab (lower-case names), from the saved ones'
    /// flags when first needed (owner, 2026-11-09, U2: on / off per tab;
    /// the saved flag is what new tabs start with).
    pub(crate) checks_on: Option<std::collections::HashSet<String>>,
    /// The saved signals and lifecycles on in this tab (lower-case names),
    /// as checks are (per tab, so a preset can say which); `None`: the
    /// saved flags.
    pub(crate) signals_on: Option<std::collections::HashSet<String>>,
    /// Checks run by themselves when something changes, or only on ▶ Run
    /// (per tab; new tabs take the last choice, `SearchPrefs::checks_auto`).
    pub(crate) checks_auto: bool,
    /// ▶ Run was pressed.
    pub(crate) checks_run: bool,
    /// Run on request only, and something changed since the last run (or
    /// it never ran).
    pub(crate) checks_stale: bool,
    /// The tab's signals without the checks' (`signals` adds them once the
    /// checks ran), and their generation.
    pub(crate) own_signals: Signals,
    pub(crate) own_gen: u64,
    /// Shared with the plot's own window.
    pub(crate) plot: plot::SharedPlot,
    /// The log view's lifecycle boundaries, by the lifecycles they are of.
    pub(crate) boundaries: Option<(Vec<usize>, Arc<Vec<view::Boundary>>)>,
    /// What `signals` was built from: (saved signals' generation, choices'
    /// generation, the selection's fingerprint); none: build again.
    pub(crate) signals_key: Option<(u64, u64, String)>,
    /// Options chosen in this tab for query and FIBEX signals, over what
    /// their pack gives (an empty `per` or `default`: none here), and their
    /// generation. Never written to the pack by itself: only "Save to
    /// pack" does (owner, 2026-11-14).
    pub(crate) query_options: std::collections::HashMap<String, nerka_core::SignalOptions>,
    /// What the picked queries' packs give each named group (`signals:`).
    pub(crate) pack_options: std::collections::HashMap<String, nerka_core::SignalOptions>,
    /// Groups whose picked queries give different options (each query and
    /// what it gives, in pick order: the first wins).
    pub(crate) option_conflicts: std::collections::HashMap<String, Vec<(String, nerka_core::SignalOptions)>>,
    pub(crate) choices_gen: u64,
    /// The events each signal shows (filtered ones per filter result).
    pub(crate) views: signals::Views,
    /// Read again: the line to show once it is loaded.
    pub(crate) reopen_at: Option<LineNo>,
    /// That line becomes the current line too (a restored session: saved
    /// again, it is the same line).
    pub(crate) reopen_select: bool,
    /// A restored session's line: its file and that file's own line
    /// (0-based), found once the files are read, in whatever order they
    /// come and whichever are gone (review 2026-11-29, R4).
    pub(crate) reopen_file: Option<(PathBuf, LineNo)>,
    /// Protocols turned off per capture (its Files window); kept when the
    /// files are read again.
    pub(crate) disabled_for: Vec<(PathBuf, Vec<String>)>,
    /// Profiles forced on single files (the Files window; remembered in
    /// `records`).
    pub(crate) profile_for: Vec<(PathBuf, String)>,
    /// Offsets of single files' times, in nanoseconds (the Files window;
    /// remembered in `records`).
    pub(crate) offset_for: Vec<(PathBuf, i64)>,
    /// FIBEX arguments used as signals (picked in the Signals panel).
    pub(crate) arg_picks: Vec<nerka_core::Argument>,
    /// Signals an agent defined here (`nerka mcp` add_signal; owner,
    /// 2026-11-26): this tab's only, not saved, until the user keeps one
    /// (Signals panel → Keep: then a saved signal like theirs).
    pub(crate) agent_signals: Vec<nerka_core::SignalDef>,
    /// The Files window: the tab's files as they are being edited.
    pub(crate) files_edit: Option<FilesEdit>,
    /// How each text file of the tab is split into rows, by path
    /// (remembered per file; a file not listed: automatic, JSON if it looks
    /// like JSON, else its profile's). Never one file's for another.
    pub(crate) records_for: Vec<(PathBuf, nerka_core::input::records::RecordSplit)>,
    /// Per signal, what of the same name it hides (Signals panel: ⚠).
    pub(crate) signal_hidden: std::collections::HashMap<String, Vec<String>>,
    /// The Records window, while it is open.
    pub(crate) records_edit: Option<records::Edit>,
    /// The files are being read in a new order or set.
    pub(crate) files_undo: Option<FilesUndo>,
    /// Several files with times: their lines interleaved by time, not one
    /// file after another.
    pub(crate) merge: bool,
    pub(crate) status: String,
}

/// A tab's files being read in a new order or set (`Tab::set_files`).
pub(crate) struct FilesUndo {
    /// The files shown before: put back if the new ones can't be one view.
    pub(crate) old: Vec<PathBuf>,
    /// The current line's file and its line in that file: where the view
    /// goes once the files are read.
    pub(crate) at: Option<(PathBuf, LineNo)>,
}

/// A tab's Files window while it is open: the files as edited, which are
/// captures, and the protocols turned off in each capture.
pub(crate) struct FilesEdit {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) captures: Vec<PathBuf>,
    pub(crate) off: Vec<(PathBuf, Vec<String>)>,
    /// The profile forced on a file ("": chosen by its rules).
    pub(crate) profile: Vec<(PathBuf, String)>,
    /// A file's offset as typed ("": none).
    pub(crate) offset: Vec<(PathBuf, String)>,
    /// How each file was read when the window opened (by path).
    pub(crate) reading: Vec<(PathBuf, nerka_core::input::timed::FileReading)>,
    pub(crate) error: Option<String>,
}

impl FilesEdit {
    pub(crate) fn of(t: &Tab) -> FilesEdit {
        let paths = &t.paths;
        let offset = (t.offset_for.iter())
            .map(|(p, ns)| (p.clone(), nerka_core::time::format_offset(*ns as f64 / 1e9)))
            .collect();
        let reading = match t.info.reading.as_slice() {
            r if r.len() == paths.len() => paths.iter().cloned().zip(r.iter().cloned()).collect(),
            _ => Vec::new(),
        };
        FilesEdit {
            paths: paths.to_vec(),
            captures: paths.iter().filter(|p| protocols::is_capture(p)).cloned().collect(),
            off: t.disabled_for.to_vec(),
            profile: t.profile_for.clone(),
            offset,
            reading,
            error: None,
        }
    }

    /// The profile forced on `path`, as edited ("": none).
    pub(crate) fn profile_of(&mut self, path: &Path) -> &mut String {
        let i = match self.profile.iter().position(|(p, _)| p == path) {
            Some(i) => i,
            None => {
                self.profile.push((path.to_path_buf(), String::new()));
                self.profile.len() - 1
            }
        };
        &mut self.profile[i].1
    }

    pub(crate) fn offset_of(&mut self, path: &Path) -> &mut String {
        let i = match self.offset.iter().position(|(p, _)| p == path) {
            Some(i) => i,
            None => {
                self.offset.push((path.to_path_buf(), String::new()));
                self.offset.len() - 1
            }
        };
        &mut self.offset[i].1
    }

    /// The forced profiles as a tab keeps them.
    pub(crate) fn profile_for(&self) -> Vec<(PathBuf, String)> {
        self.profile.iter().filter(|(p, n)| !n.is_empty() && self.paths.contains(p)).cloned().collect()
    }

    /// The offsets as a tab keeps them (nanoseconds), or the first that
    /// isn't one.
    pub(crate) fn offset_for(&self) -> Result<Vec<(PathBuf, i64)>, String> {
        let mut out = Vec::new();
        for (p, text) in self.offset.iter().filter(|(p, t)| !t.trim().is_empty() && self.paths.contains(p)) {
            let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
            let d = nerka_core::time::parse_offset(text)
                .ok_or_else(|| format!("{name}: '{text}' isn't an offset (+3h, -0.250s, 90s, -2m)"))?;
            if d != 0.0 {
                out.push((p.clone(), (d * 1e9).round() as i64));
            }
        }
        Ok(out)
    }

    pub(crate) fn off_for(&mut self, path: &Path) -> &mut Vec<String> {
        let i = match self.off.iter().position(|(p, _)| p == path) {
            Some(i) => i,
            None => {
                self.off.push((path.to_path_buf(), Vec::new()));
                self.off.len() - 1
            }
        };
        &mut self.off[i].1
    }

    /// The choice as a tab keeps it: files of the tab with something off.
    pub(crate) fn disabled_for(&self) -> Vec<(PathBuf, Vec<String>)> {
        self.off.iter().filter(|(p, off)| !off.is_empty() && self.paths.contains(p)).cloned().collect()
    }
}

impl Tab {
    #[cfg(test)]
    pub(crate) fn open(ctx: &egui::Context, path: PathBuf, prefs: &SearchPrefs) -> Self {
        Self::open_many(ctx, vec![path], prefs, None)
    }

    /// One tab for `paths`: one file, or several one after another
    /// (nerka_core::open_many checks they go together: text with text, JSON
    /// with JSON of the same keys, messages of any protocols mixed).
    /// `fibex` describes DLT non-verbose messages.
    pub(crate) fn open_many(
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        prefs: &SearchPrefs,
        fibex: Option<Arc<nerka_core::Fibex>>,
    ) -> Self {
        let ps = paths.clone();
        let mut options = prefs.open_options();
        options.fibex = fibex;
        // As each file was read last time (Records…, the Files window).
        nerka_core::saved::add_remembered(&mut options, &paths);
        let (records_for, profile_for, offset_for) =
            (options.records_for.clone(), options.profile_for.clone(), options.offset_for.clone());
        // The last choice is for several files; one file starts unsorted
        // (its menu's Sort by time).
        let merge = prefs.merge_by_time && paths.len() > 1;
        // An agent's signals on these files, as it left them.
        let agent_signals = agent::remembered_signals(&paths);
        Self {
            path: paths[0].clone(),
            paths,
            part_files: Vec::new(),
            mixed: None,
            open_error: None,
            filter_failed: None,
            load_note: None,
            info: Default::default(),
            skips_ui: Default::default(),
            file: None,
            // Files that know their times (DLT, captures) in the order they
            // start, their lines interleaved by time if that was last chosen.
            loading: Some(Job::spawn(ctx, move |prog| nerka_core::open_view(&ps, &options, merge, prog))),
            main_view: ViewState::with_free_keys(),
            hits_view: ViewState::default(),
            columns: Columns::default(),
            mode: prefs.mode,
            picked_mode: prefs.mode,
            pattern: String::new(),
            options: prefs.options.clone(),
            session: Session::new(),
            stage_jobs: Vec::new(),
            filter_exp: None,
            picks: Picks::default(),
            preset: None,
            colors_exp: None,
            colors_set: None,
            colors_shown: None,
            search: SearchBox {
                mode: prefs.search_mode,
                picked: prefs.search_mode,
                regex: prefs.search_regex,
                ignore_case: prefs.search_ignore_case,
                ..SearchBox::default()
            },
            filter_recall: recall::Recall::default(),
            chips_open: false,
            filter_preview: PreviewCache::default(),
            bookmarks: Bookmarks::default(),
            marks_base: Bookmarks::default(),
            marks_stamp: None,
            marks_changed: false,
            notes: NoteMode::default(),
            shown_signals: Vec::new(),
            marks_open: Default::default(),
            mark_rename: None,
            detail: None,
            signals: Signals::default(),
            signals_gen: 0,
            signals_ui: signals::SignalsUi::default(),
            signals_job: None,
            checks_ui: Default::default(),
            patterns: Default::default(),
            check_results: Vec::new(),
            checks_job: None,
            checks_key: None,
            own_fp: None,
            checks_on: None,
            signals_on: None,
            checks_auto: prefs.checks_auto,
            checks_run: false,
            checks_stale: false,
            own_signals: Signals::default(),
            own_gen: 0,
            plot: Default::default(),
            boundaries: None,
            signals_key: None,
            query_options: Default::default(),
            pack_options: Default::default(),
            option_conflicts: Default::default(),
            choices_gen: 0,
            views: signals::Views::default(),
            reopen_at: None,
            reopen_select: false,
            reopen_file: None,
            disabled_for: Vec::new(),
            profile_for,
            offset_for,
            arg_picks: Vec::new(),
            agent_signals,
            files_edit: None,
            records_for,
            signal_hidden: Default::default(),
            records_edit: None,
            files_undo: None,
            merge,
            status: String::new(),
        }
    }

    pub(crate) fn title(&self) -> String {
        let name =
            |p: &Path| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
        match self.paths.len() {
            0 | 1 => name(&self.path),
            n => format!("{} + {}", name(&self.path), n - 1),
        }
    }

    /// Every file of the tab, one per line (hover text).
    pub(crate) fn files_text(&self) -> String {
        self.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.loading.is_some() || !self.stage_jobs.is_empty() || self.signals_job.is_some() || self.patterns.is_busy()
    }

    /// The tab as the Patterns window sees it, once its file is read.
    pub(crate) fn tab_ref(&self) -> Option<patterns::TabRef> {
        let file = self.file.clone()?;
        let lifecycles = self
            .signals
            .lifecycles()
            .filter_map(|d| {
                Some(patterns::LifeRef {
                    name: d.name().to_owned(),
                    lines: d.lines().and_then(|r| r.query()).map(|q| q.source().to_owned()),
                    found: d.cached(&*file)?,
                })
            })
            .collect();
        Some(patterns::TabRef {
            id: self.patterns.id(),
            title: self.title(),
            kept: self.session.result().cloned(),
            filter: self.session.filter().map(|f| f.nfd()),
            cx: self.session.context().clone(),
            lifecycles,
            file,
        })
    }

    pub(crate) fn cancel_jobs(&mut self) {
        if let Some(j) = self.loading.take() {
            j.cancel();
        }
        for (_, _, j) in self.stage_jobs.drain(..) {
            j.cancel();
        }
        // What was running runs again once there is something to run on.
        self.session.requeue_running();
        if let Some(j) = self.signals_job.take() {
            j.cancel();
        }
        self.patterns.cancel();
    }

    /// The lines the filter keeps, once in (`None`: no filter yet).
    pub(crate) fn result(&self) -> Option<&Arc<SearchResult>> {
        self.session.result()
    }

    /// The search hits, with the names and colours of their queries.
    pub(crate) fn search_hits(&self) -> Option<(Arc<ActiveSearch>, Arc<SearchHits>)> {
        Some((self.search.shown.clone()?, self.session.hits()?.clone()))
    }

    /// The line colours, with the names and colours of their queries.
    pub(crate) fn line_colors(&self) -> Option<(Arc<ActiveSearch>, Arc<SearchHits>)> {
        Some((self.colors_shown.clone()?, self.session.colors()?.clone()))
    }

    /// The job running for a stage of the session.
    pub(crate) fn stage_job(&self, stage: Stage) -> Option<&Job<Output>> {
        self.stage_jobs.iter().find(|(s, _, _)| *s == stage).map(|(_, _, j)| j)
    }

    /// Start what the session says is due, each stage in a thread of its
    /// own (a stage's older job is cancelled: its result would be ignored).
    pub(crate) fn kick(&mut self, ctx: &egui::Context) {
        for t in self.session.tasks() {
            let (stage, ticket) = (t.stage, t.ticket);
            if let Some(i) = self.stage_jobs.iter().position(|(s, _, _)| *s == stage) {
                self.stage_jobs.remove(i).2.cancel();
            }
            self.stage_jobs.push((stage, ticket, Job::spawn(ctx, move |prog| t.run(prog))));
        }
    }

    pub(crate) fn search_prefs(&self) -> SearchPrefs {
        SearchPrefs {
            mode: self.picked_mode,
            options: self.options.clone(),
            search_mode: self.search.picked,
            search_regex: self.search.regex,
            search_ignore_case: self.search.ignore_case,
            ..SearchPrefs::default()
        }
    }

    /// History tag for the current filter: `auto`, `text`, `regex` or `query`.
    pub(crate) fn filter_tag(&self) -> &'static str {
        match self.mode {
            Mode::Auto => "auto",
            Mode::Text if self.options.fixed_string => "text",
            Mode::Text => "regex",
            Mode::Query => "query",
        }
    }

    /// Set the filter from a history tag and pattern; unknown tags are ignored.
    pub(crate) fn set_filter(&mut self, tag: &str, pattern: &str) -> bool {
        match tag {
            "text" | "regex" => {
                self.mode = Mode::Text;
                self.options.fixed_string = tag == "text";
            }
            "query" => self.mode = Mode::Query,
            "auto" => self.mode = Mode::Auto,
            _ => return false,
        }
        self.pattern = pattern.to_owned();
        true
    }

    /// The tab's signals were edited: queries that use them run again.
    pub(crate) fn signals_changed(&mut self, ctx: &egui::Context) {
        self.signals_gen += 1;
        self.collect_signals(ctx);
        // What uses them is compiled again with them and runs again.
        for (stage, e) in self.session.set_signals(self.signals.clone()) {
            self.status = format!("{}: {e}", if stage == Stage::Filter { "Filter" } else { "Search" });
            if stage == Stage::Search {
                self.search.active = None;
            }
        }
        // Boxes whose text couldn't compile before (a signal not built yet,
        // as at startup) are tried again.
        if self.pattern.contains('@') && self.session.filter().is_none() && self.file.is_some() {
            self.start_search(ctx);
        }
        if self.search.pattern.contains('@') && self.search.active.is_none() && self.file.is_some() {
            self.run_search_box(ctx);
        }
        self.kick(ctx);
    }

    /// Plotted lanes whose signal the tab doesn't have but the FIBEX files
    /// describe (a plot kept in another tab): their arguments become the
    /// tab's signals, as ticking them in the Signals panel does. DLT tabs
    /// only. Returns whether any was picked.
    pub(crate) fn pick_plotted_arguments(&mut self, args: &[nerka_core::Argument]) -> bool {
        if args.is_empty() || !self.file.as_ref().is_some_and(|f| !f.columns().is_empty()) {
            return false;
        }
        let missing: Vec<String> = plot::lock(&self.plot)
            .plotted
            .iter()
            .filter(|n| self.signals.get(n).is_none() && !self.arg_picks.iter().any(|a| a.name == **n))
            .cloned()
            .collect();
        let found: Vec<_> = args.iter().filter(|a| missing.contains(&a.name)).cloned().collect();
        if found.is_empty() {
            return false;
        }
        self.arg_picks.extend(found);
        self.choices_gen += 1;
        true
    }

    /// The tab's text files (those read with a profile; before the files
    /// are read, those that aren't captures or `.dlt`).
    pub(crate) fn text_paths(&self) -> Vec<PathBuf> {
        match self.info.reading.as_slice() {
            r if r.len() == self.paths.len() => {
                (self.paths.iter().zip(r)).filter(|(_, r)| !r.profile.is_empty()).map(|(p, _)| p.clone()).collect()
            }
            // Read without reading info: one DLT file or capture (text files
            // and views of several files have it for each file). Not opened
            // to tell: over sshfs every open drops the file's cached pages.
            _ if self.file.is_some() => Vec::new(),
            _ => (self.paths.iter())
                .filter(|p| !protocols::is_capture(p) && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dlt")))
                .cloned()
                .collect(),
        }
    }

    /// The split chosen for `path`, if one is.
    pub(crate) fn split_of(&self, path: &Path) -> Option<&nerka_core::input::records::RecordSplit> {
        self.records_for.iter().find(|(p, _)| p == path).map(|(_, s)| s)
    }

    /// What the tab chose for its files: records, protocols, profiles,
    /// offsets.
    pub(crate) fn file_options(&self, options: &mut nerka_core::OpenOptions) {
        options.records_for = self.records_for.clone();
        options.disabled_for = self.disabled_for.clone();
        options.profile_for = self.profile_for.clone();
        options.offset_for = self.offset_for.clone();
    }

    /// Read the tab's files again (other FIBEX files): filter, search and
    /// selection stay, and so does the current line.
    pub(crate) fn reopen(&mut self, ctx: &egui::Context, prefs: &SearchPrefs, fibex: Option<Arc<nerka_core::Fibex>>) {
        let line = self.current_line();
        self.cancel_jobs();
        let ps = self.paths.clone();
        let mut options = prefs.open_options();
        options.fibex = fibex;
        self.file_options(&mut options);
        self.file = None;
        self.reopen_at = Some(line);
        self.open_error = None;
        self.loading = Some(self.open_job(ctx, ps, options));
    }

    /// Show `paths` in this tab instead (the Files window: reordered, added,
    /// removed). The tab keeps its filter, search, selection and signals;
    /// the view goes to the same line of the same file if it is still
    /// there. The current files stay shown until the new set is read, and
    /// stay if it can't be one view (files of different kinds).
    pub(crate) fn set_files(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        prefs: &SearchPrefs,
        fibex: Option<Arc<nerka_core::Fibex>>,
    ) {
        if paths.is_empty() || paths == self.paths {
            return;
        }
        let line = self.current_line();
        let at = self
            .part_files
            .iter()
            .position(|&(first, n)| line >= first && line < first + n)
            .and_then(|i| Some((self.paths.get(i)?.clone(), line - self.part_files[i].0)));
        if let Some(j) = self.loading.take() {
            j.cancel();
        }
        let ps = paths.clone();
        let old = std::mem::replace(&mut self.paths, paths);
        // A list changed twice before it was read goes back to the first.
        let old = self.files_undo.take().map_or(old, |u| u.old);
        self.files_undo = Some(FilesUndo { old, at });
        let mut options = prefs.open_options();
        options.fibex = fibex;
        self.file_options(&mut options);
        self.open_error = None;
        self.loading = Some(self.open_job(ctx, ps, options));
    }

    /// Read `paths` again: in this order, or merged by time (one file:
    /// sorted by time).
    pub(crate) fn open_job(
        &self,
        ctx: &egui::Context,
        ps: Vec<PathBuf>,
        options: nerka_core::OpenOptions,
    ) -> Job<Opened> {
        if self.merge && ps.len() == 1 {
            return Job::spawn(ctx, move |prog| {
                let f = nerka_core::open_many(&ps, &options, prog)?;
                Ok((nerka_core::sort_by_time(f, prog)?, ps))
            });
        }
        if self.merge {
            return Job::spawn(ctx, move |prog| nerka_core::open_merged_by_time(&ps, &options, prog));
        }
        Job::spawn(ctx, move |prog| nerka_core::open_many(&ps, &options, prog).map(|f| (f, ps)))
    }

    /// Change what this tab chose for a query or FIBEX signal; a choice
    /// that leaves it as the pack gives it is dropped.
    pub(crate) fn choose_option(&mut self, name: &str, change: impl FnOnce(&mut nerka_core::SignalOptions)) {
        // By the signal's name, which is lower case.
        let name = &name.to_ascii_lowercase();
        let mut o = self.query_options.get(name).cloned().unwrap_or_default();
        change(&mut o);
        let pack = self.pack_options.get(name).cloned().unwrap_or_default();
        if signals::to_save(&o, &pack) == signals::to_save(&Default::default(), &pack) {
            self.query_options.remove(name);
        } else {
            self.query_options.insert(name.to_owned(), o);
        }
        self.choices_gen += 1;
    }

    /// "Save to pack": write what this tab chose for query signal `name`
    /// into the `signals:` line of the picked queries with that group, then
    /// drop the tab's choice (the pack has it now). Never done by itself
    /// (owner, 2026-11-14). Returns what to say.
    pub(crate) fn save_options_to_pack(&mut self, lib: &mut Library, name: &str) -> Result<String, String> {
        let name = &name.to_ascii_lowercase();
        let tab = self.query_options.get(name).cloned().unwrap_or_default();
        let pack = self.pack_options.get(name).cloned().unwrap_or_default();
        let options = signals::to_save(&tab, &pack);
        let (packs, locals) = self.picks.save_signal_options(lib, name, &options)?;
        self.query_options.remove(name);
        self.choices_gen += 1;
        let line = if options.is_empty() { "no options".to_owned() } else { format!("{name}:{}", options.spec()) };
        let mut said = format!("@{name}: {line}");
        if !packs.is_empty() {
            said += &format!(", saved in pack {}", packs.join(", "));
        }
        if locals > 0 {
            said += &format!(
                ", kept in {locals} edited quer{} (save it to write its pack)",
                if locals == 1 { "y" } else { "ies" }
            );
        }
        Ok(said)
    }

    /// An agent's signals here changed: remembered for the tab's files
    /// (back when they're opened again, split or moved).
    pub(crate) fn remember_agent_signals(&mut self) {
        if let Err(e) = agent::remember_signals(&self.paths, &self.agent_signals) {
            self.status = format!("Could not remember the agent's signals: {e}");
        }
    }

    /// Build the tab's signals again if what they come from changed: the
    /// file's `@time`, the user's `saved` signals, the named groups of the
    /// selection's included and signal queries (with the kinds and scopes
    /// chosen here).
    pub(crate) fn refresh_signals(&mut self, ctx: &egui::Context, lib: &Library, saved: &Signals, saved_gen: u64) {
        let Some(file) = self.file.clone() else { return };
        // The library queries lifecycles use: an edit there finds them again.
        let lifecycle_queries: Vec<Option<&str>> = saved
            .lifecycles()
            .flat_map(|l| l.unresolved())
            .map(|id| lib.get(id).map(|(_, q)| q.text.as_str()))
            .collect();
        let fingerprint = format!(
            "{:?}{:?}{lifecycle_queries:?}{:?}",
            self.picks
                .nodes
                .iter()
                .map(|n| (n.role, &n.text, &n.parent, &n.source, n.edited, n.detached, &n.signals))
                .collect::<Vec<_>>(),
            self.picks.params,
            self.agent_signals.iter().map(|d| d.spec()).collect::<Vec<_>>()
        );
        let key = (saved_gen, self.choices_gen, fingerprint);
        if self.signals_key.as_ref() == Some(&key) {
            return;
        }
        self.signals_key = Some(key);
        let mut s = Signals::default().for_source(&*file);
        let mut hidden: std::collections::HashMap<String, Vec<String>> = Default::default();
        // What a signal of a name taken already would have been: said on
        // the one that has it.
        let mut hide = |name: &str, what: String| hidden.entry(name.to_ascii_lowercase()).or_default().push(what);
        // The saved ones switched on (owner, 2026-11-07: off keeps them),
        // as this tab has them.
        for d in saved.iter().filter(|d| self.signal_on(d)) {
            if d.name() == "time" && s.get("time").is_some_and(|t| t.is_from_source()) {
                hide("time", "the file's own time (built in)".into());
            }
            s.set((**d).clone());
        }
        // Those the files' profiles switch on, each for its files only (a
        // saved one of the name wins).
        let from_profiles = profiles::current().signals_for(&file.info().reading);
        for c in &from_profiles.clashes {
            if let Some(name) = c.strip_prefix('@').and_then(|c| c.split(':').next()) {
                hide(name, c.clone());
            }
        }
        for d in from_profiles.signals {
            if s.get(d.name()).is_none() {
                s.set(d);
            } else {
                hide(d.name(), format!("profile {}'s: {}", d.profiles().join(", "), d.spec()));
            }
        }
        // FIBEX arguments picked in the Signals panel.
        for a in &self.arg_picks {
            let query = match &a.ecu {
                Some(ecu) => format!("mid == {} AND ecu == \"{ecu}\"", a.mid),
                None => format!("mid == {}", a.mid),
            };
            let from = format!("FIBEX message {}: {}", a.mid, a.message);
            // By the signal's name, which is lower case (an argument's may not be).
            let options = self.query_options.get(&a.name.to_ascii_lowercase()).cloned().unwrap_or_default();
            let kind = options.kind.unwrap_or(a.ty.kind());
            if s.get(&a.name).is_some() {
                hide(&a.name, format!("the FIBEX argument {} ({from})", a.name));
            } else if let Ok(d) = nerka_core::SignalDef::argument(&a.name, kind, &query, a.index, &from) {
                // A default that doesn't fit the kind is left out.
                let without_default = nerka_core::SignalOptions { default: None, ..options.clone() };
                if let Ok(d) = options.apply(d.clone()).or_else(|_| without_default.apply(d)) {
                    s.set(d);
                }
            }
        }
        self.pack_options.clear();
        self.option_conflicts.clear();
        if let Ok(a) = self.picks.expand(lib) {
            let parts: Vec<nerka_core::QueryPart<'_>> = a
                .exp
                .parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.role != Role::Exclude)
                .map(|(i, p)| nerka_core::QueryPart { name: &a.names[i], nfd: a.exp.part_nfd(p), pins: &a.pins[i] })
                .collect();
            // The first query that gives a group an option wins, as in core;
            // queries that give one differently are a conflict, shown
            // (owner, 2026-11-15).
            let mut given: std::collections::HashMap<String, Vec<(String, nerka_core::SignalOptions)>> =
                Default::default();
            for p in &parts {
                for (g, o) in p.pins.iter().filter(|(g, _)| p.nfd.contains(&format!("<{g}>"))) {
                    // A value is its query's, not the signal's: no conflict.
                    let o = nerka_core::SignalOptions { value: None, ..o.clone() };
                    // Keyed by the signal's name: lower case.
                    let e = self.pack_options.entry(g.to_ascii_lowercase()).or_default();
                    *e = e.over(&o);
                    given.entry(g.to_ascii_lowercase()).or_default().push((p.name.to_owned(), o));
                }
            }
            self.option_conflicts = given
                .into_iter()
                .filter(|(_, list)| list.iter().any(|(_, a)| list.iter().any(|(_, b)| disagree(a, b))))
                .collect();
            let chosen = |g: &str| self.query_options.get(g).cloned();
            for d in nerka_core::query_signals(&parts, &*file, &chosen) {
                // A saved signal of the same name wins.
                if s.get(d.name()).is_none() {
                    s.set(d);
                } else {
                    hide(d.name(), format!("the group (?<{}>…) of query {}", d.group(), d.queries().join(", ")));
                }
            }
        }
        // An agent's, last: a name taken since it was added is the other's.
        for d in &self.agent_signals {
            if s.get(d.name()).is_none() {
                s.set(d.clone());
            } else {
                hide(d.name(), format!("an agent's (🤖): {}", d.spec()));
            }
        }
        // Library queries in lifecycles, expanded; what isn't loaded says so.
        if let Some(e) = s.resolve_lifecycles(lib).into_iter().next() {
            self.status = e;
        }
        self.signal_hidden = hidden;
        // The same definitions as before, on this file (a Selection change
        // that makes no signal: an Exclude query, one without named
        // groups): nothing changed, so the checks, filters and the plot
        // don't run again or go out of date (owner, 2026-11-10).
        let fp = (file.data_id(), s.fingerprint());
        if self.own_fp.as_ref() == Some(&fp) {
            return;
        }
        self.own_fp = Some(fp);
        // What the signals built before collected stays: only new
        // definitions collect their events.
        s.adopt_caches(&self.signals);
        // The checks' signals come back when they ran with these.
        self.own_signals = s.clone();
        self.own_gen += 1;
        self.signals = s;
        self.signals_changed(ctx);
    }

    /// Whether a saved signal or lifecycle is on in this tab: the tab's
    /// choice, else its saved flag.
    pub(crate) fn signal_on(&self, d: &nerka_core::SignalDef) -> bool {
        self.signals_on.as_ref().map_or(d.is_on(), |on| on.contains(&d.name().to_lowercase()))
    }

    /// Switch a saved signal or lifecycle on or off in this tab only.
    pub(crate) fn switch_signal(&mut self, saved: &Signals, name: &str, on: bool) {
        let set = self
            .signals_on
            .get_or_insert_with(|| saved.iter().filter(|d| d.is_on()).map(|d| d.name().to_lowercase()).collect());
        if on {
            set.insert(name.to_lowercase());
        } else {
            set.remove(&name.to_lowercase());
        }
        self.choices_gen += 1;
    }

    /// Whether a check is on in this tab: the tab's choice, else its saved
    /// flag (as [`Self::signal_on`]).
    pub(crate) fn check_on(&self, c: &nerka_core::check::CheckDef) -> bool {
        self.checks_on.as_ref().map_or(c.is_on(), |on| on.contains(&c.name().to_lowercase()))
    }

    /// The checks on in this tab, from the saved ones' flags at first.
    pub(crate) fn checks_on(&mut self, saved: &nerka_core::check::Checks) -> &mut std::collections::HashSet<String> {
        self.checks_on
            .get_or_insert_with(|| saved.iter().filter(|c| c.is_on()).map(|c| c.name().to_lowercase()).collect())
    }

    /// Run the tab's checks on its file in the background when they, the
    /// signals (lifecycles), the library queries they use, the file or
    /// the checks on here changed (on request: only on ▶ Run, marked out
    /// of date till then); take the results of a finished run.
    pub(crate) fn poll_checks(
        &mut self,
        ctx: &egui::Context,
        checks: &nerka_core::check::Checks,
        checks_gen: u64,
        lib: &Library,
    ) {
        if let Some((job, gen_)) = &self.checks_job
            && let Poll::Done(r, _) = job.poll()
        {
            // The tab's signals plus each check's (owner, 2026-11-07: checks
            // cascade): filters and the plot use them. A run with signals
            // that changed since is dropped.
            if let Ok(run) = r
                && *gen_ == self.own_gen
            {
                self.check_results = run.results;
                self.signals = run.signals;
                self.signals_changed(ctx);
            }
            self.checks_job = None;
        }
        let Some(file) = self.file.clone() else { return };
        let on = self.checks_on(checks).clone();
        let mut names: Vec<&String> = on.iter().collect();
        names.sort();
        let queries: Vec<Option<&str>> =
            checks.iter().flat_map(|c| c.unresolved()).map(|id| lib.get(id).map(|(_, q)| q.text.as_str())).collect();
        let key = (file.data_id(), self.own_gen, checks_gen, format!("{queries:?}"), format!("{names:?}"));
        if self.checks_key.as_ref() == Some(&key) && !self.checks_run {
            return;
        }
        if !self.checks_auto && !self.checks_run {
            self.checks_stale = true;
            return;
        }
        self.checks_run = false;
        self.checks_stale = false;
        self.checks_key = Some(key);
        if let Some((j, _)) = self.checks_job.take() {
            j.cancel();
        }
        let checks = checks.switched(|c| on.contains(&c.name().to_lowercase()));
        let (signals, lib) = (self.own_signals.clone(), lib.clone());
        let job = Job::background(ctx, move |p| checks.run_all(&*file, &signals, &lib, p));
        self.checks_job = Some((job, self.own_gen));
    }

    /// Collect the events of every signal in the background, so the panel
    /// shows states without waiting for a filter to need them.
    pub(crate) fn collect_signals(&mut self, ctx: &egui::Context) {
        if let Some(j) = self.signals_job.take() {
            j.cancel();
        }
        let Some(file) = self.file.clone() else { return };
        if self.signals.is_empty() {
            return;
        }
        let signals = self.signals.clone();
        // Signals keyed by a field together, the rest one by one; a
        // definition that doesn't fit the file says so in the panel.
        self.signals_job = Some(Job::background(ctx, move |prog| signals.collect(&*file, prog)));
    }

    pub(crate) fn build_filter(&self) -> Result<Filter, String> {
        let schema = self.file.as_ref().map(|f| f.schema()).unwrap_or_default();
        read_box(self.mode, &self.pattern, &self.options, schema, &self.signals).0
    }

    /// Start searching with the current filter; returns whether a search
    /// was started (so the caller can record it in the history).
    pub(crate) fn start_search(&mut self, ctx: &egui::Context) -> bool {
        if self.file.is_none() {
            return false;
        }
        if self.filter_exp.as_ref().is_some_and(|a| a.exp.nfd != self.pattern) {
            self.filter_exp = None;
        }
        self.filter_failed = None;
        if self.pattern.trim().is_empty() {
            let cur = self.current_line();
            self.session.set_filter(None);
            self.goto_line(cur);
            self.status.clear();
            // The colours follow the selection (it may have changed too).
            self.recolor(ctx);
            return false;
        }
        match self.build_filter() {
            Ok(f) => {
                self.session.set_filter(Some(f));
                // Run over the new result once it is in.
                self.recolor(ctx);
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }

    /// The bookmarks changed: a filter, search or line colour that uses
    /// `bookmark` runs again with them (the filter that ran, not the box's
    /// text, which may have been edited since; the session decides).
    pub(crate) fn bookmarks_changed(&mut self, ctx: &egui::Context) {
        self.session.set_bookmarks(self.bookmarks.clone());
        self.kick(ctx);
    }

    /// Advance background jobs. Returns `false` if the file failed to open
    /// (the tab should then be closed; `status` holds the reason).
    pub(crate) fn poll_jobs(&mut self, ctx: &egui::Context) -> bool {
        if std::mem::take(&mut self.marks_changed) {
            self.bookmarks_changed(ctx);
        }
        if let Some(job) = &self.signals_job {
            match job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(50)),
                Poll::Done(..) => self.signals_job = None,
            }
        }
        if let Some(job) = &self.loading {
            match job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(50)),
                Poll::Done(r, took) => {
                    self.loading = None;
                    match r {
                        Ok((f, order)) => {
                            if order != self.paths {
                                self.path = order[0].clone();
                                self.paths = order;
                            }
                            if let Some(FilesUndo { at, .. }) = self.files_undo.take() {
                                // Other files: what referred to the old lines goes.
                                self.cancel_jobs();
                                self.path = self.paths[0].clone();
                                self.detail = None;
                                self.main_view = ViewState::with_free_keys();
                                self.hits_view = ViewState::default();
                                let parts = f.part_files();
                                self.reopen_at = Some(
                                    at.and_then(|(path, off)| {
                                        let i = self.paths.iter().position(|p| *p == path)?;
                                        let (first, n) = *parts.get(i)?;
                                        Some(first + off.min(n.saturating_sub(1)))
                                    })
                                    .unwrap_or(0),
                                );
                            }
                            self.status = match self.paths.len() {
                                1 if f.reordered().is_some() => {
                                    format!("Sorted {} lines by time in {took:.2?}", f.line_count())
                                }
                                1 if self.merge => {
                                    format!("Indexed {} lines; not sorted: its lines have no times", f.line_count())
                                }
                                1 => format!("Indexed {} lines in {took:.2?}", f.line_count()),
                                n if f.reordered().is_some() => {
                                    format!("Sorted {} lines of {n} files by time in {took:.2?}", f.line_count())
                                }
                                n if self.merge => {
                                    // Which files keep it from being merged.
                                    let parts = f.parts().unwrap_or_default();
                                    let names: Vec<String> = self
                                        .paths
                                        .iter()
                                        .map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned())
                                        .collect();
                                    let without = nerka_core::without_times(
                                        names.iter().map(String::as_str).zip(parts.iter().map(|p| &*p.source)),
                                    );
                                    format!(
                                        "Indexed {} lines of {n} files; not sorted: {} {} lines without times",
                                        f.line_count(),
                                        if without.is_empty() {
                                            "not every file".to_owned()
                                        } else {
                                            without.join(", ")
                                        },
                                        if without.len() == 1 { "has" } else { "have" }
                                    )
                                }
                                n => format!("Indexed {} lines of {n} files in {took:.2?}", f.line_count()),
                            };
                            // Asked for but not done: the menu's box goes off, so it
                            // says what the view is (owner, 2026-11-15: it stayed
                            // ticked over files one after another). The remembered
                            // choice for new tabs stays.
                            if self.merge && f.reordered().is_none() {
                                self.merge = false;
                            }
                            if let Some(note) = self.load_note.take() {
                                self.status = format!("{note} · {}", self.status);
                            }
                            // What reading it dropped: the first here, all in
                            // the top bar's hover.
                            self.info = f.info();
                            if let Some(first) = self.info.notes.first() {
                                self.status += &format!(" · ⚠ {first}");
                                if self.info.notes.len() > 1 {
                                    self.status += &format!(" (and {} more)", self.info.notes.len() - 1);
                                }
                                self.status += ": click ⚠ in the top bar for where";
                            }
                            self.part_files = f.part_files();
                            self.bookmarks = self.load_bookmarks(&*f).unwrap_or_else(|e| {
                                self.status = format!("Could not read bookmarks: {e}");
                                Bookmarks::default()
                            });
                            self.marks_base = self.bookmarks.clone();
                            self.marks_stamp = Some(self.marks_stamp_now());
                            self.columns = Columns::from_defs(f.columns());
                            let f: Arc<dyn LogSource> = Arc::from(f);
                            self.file = Some(f.clone());
                            // Every query runs again on the file read.
                            self.session.set_bookmarks(self.bookmarks.clone());
                            self.session.set_source(f);
                            // Built with the next frame (`@time` if the
                            // file knows its lines' times).
                            self.signals_key = None;
                            if let Some(line) = self.reopen_at.take() {
                                self.goto_line(line);
                                if std::mem::take(&mut self.reopen_select) {
                                    self.main_view.selected = Some(self.row_of_line(line));
                                }
                            }
                            if let Some((path, line)) = self.reopen_file.take()
                                && let Some(k) = self.paths.iter().position(|p| same_file(p, &path))
                                && let Some(row) = self
                                    .file
                                    .clone()
                                    .and_then(|f| nerka_core::agent::row_of_file_line(&*f, k, line).ok())
                            {
                                self.goto_line(row);
                                self.main_view.selected = Some(self.row_of_line(row));
                            }
                            // Library picks put in the Search box before the
                            // file was read couldn't know its fields (`apid`):
                            // they run now (`--search-pick` at startup).
                            if self.search.active.is_none() && !self.search.terms.is_empty() {
                                self.run_search_box(ctx);
                            }
                            if !self.pattern.trim().is_empty() {
                                self.start_search(ctx);
                            } else {
                                self.recolor(ctx);
                            }
                            self.kick(ctx);
                        }
                        // The Files window's list can't be read: the files
                        // shown stay.
                        Err(e) if self.files_undo.is_some() && !matches!(e, nerka_core::Error::Cancelled) => {
                            self.paths = self.files_undo.take().expect("checked").old;
                            self.status = format!("Files not changed: {e}");
                        }
                        Err(nerka_core::Error::Cancelled) => return false,
                        // Several files of different kinds: opened as tabs.
                        Err(nerka_core::Error::MixedKinds(why)) if self.paths.len() > 1 => {
                            self.mixed = Some(why);
                            return false;
                        }
                        Err(e) => {
                            // One of several files names itself (R7).
                            let why = match &e {
                                nerka_core::Error::Open { .. } => e.to_string(),
                                e => {
                                    let src =
                                        std::error::Error::source(e).map(|s| format!(" ({s})")).unwrap_or_default();
                                    format!("{}: {e}{src}", self.path.display())
                                }
                            };
                            self.status = format!("Cannot open {why}");
                            self.open_error = Some(why);
                            return false;
                        }
                    }
                }
            }
        }
        let mut i = 0;
        while i < self.stage_jobs.len() {
            let Poll::Done(r, took) = self.stage_jobs[i].2.poll() else {
                ctx.request_repaint_after(Duration::from_millis(50));
                i += 1;
                continue;
            };
            let (stage, ticket, _) = self.stage_jobs.remove(i);
            // Where the view is, before the filter's lines change.
            let cur = self.current_line();
            match self.session.finish(ticket, r) {
                Ok(Finished::Done(Stage::Filter)) => {
                    self.filter_failed = None;
                    let n = self.result().map_or(0, |r| r.lines.len());
                    // Records counted as records (owner, 2026-11-25).
                    let what =
                        if self.file.as_ref().is_some_and(|f| f.file_line(0).is_some()) { "records" } else { "lines" };
                    self.status = format!("Filter keeps {n} {what} ({took:.2?})");
                    // What it can't find (a `proto` no message has, `net.*`
                    // of senders not kept): said (2026-11-08 R8, 2026-11-09 R2).
                    if let (Some(f), Some(file)) = (self.session.filter(), &self.file)
                        && let Filter::Query(q) = &**f
                    {
                        for w in nerka_core::query_warnings(q, &**file) {
                            self.status += &format!(" · ⚠ {w}");
                        }
                    }
                    self.goto_line(cur);
                }
                Ok(Finished::Done(Stage::Search)) => {
                    self.search.shown = self.search.active.clone();
                    if let Some((a, hits)) = self.search_hits() {
                        let mut msg = format!("{} search hits in {took:.2?}", hits.len());
                        if a.names.len() > 1 {
                            let counts = hits.counts(a.names.len());
                            let per: Vec<String> =
                                a.names.iter().zip(counts).map(|(n, c)| format!("{} {c}", short(n))).collect();
                            msg += &format!(" ({})", per.join(" · "));
                        }
                        if let Some(why) = &self.filter_failed {
                            msg = format!("Filter failed: {why}; every line is shown · {msg}");
                        }
                        self.status = msg;
                    }
                    self.hits_view = ViewState::default();
                }
                Ok(Finished::Done(Stage::Colors)) => self.colors_shown = self.colors_set.clone(),
                Ok(Finished::Ignored) => {}
                // The failed filter's lines aren't the old filter's (R5).
                Err(e) if stage == Stage::Filter => {
                    self.status = format!("Filter failed: {e}; every line is shown");
                    self.filter_failed = Some(e.to_string());
                }
                Err(e) => self.status = format!("Failed: {e}"),
            }
            // A filter result lets the search and the colours run over it.
            self.kick(ctx);
        }
        true
    }

    /// Apply the Selection pane: its queries, expanded, go into the Filter
    /// bar and the filter runs. Returns the text to record in the history.
    /// What the command line gives a tab at start: its selection (`--pick`,
    /// `--signal-pick`, …) and a Filter box (`-q`, `-r`, `-t`). The box
    /// given wins over the selection's filter, which would otherwise replace
    /// it (with signal picks alone: by no filter); the selection still
    /// colours lines and gives signals.
    pub(crate) fn start_with(&mut self, ctx: &egui::Context, lib: &Library, picks: Picks, typed: Option<(&str, &str)>) {
        self.picks = picks;
        if !self.picks.nodes.is_empty() {
            self.apply_selection(ctx, lib);
        }
        if let Some((tag, pattern)) = typed
            && self.set_filter(tag, pattern)
            && self.file.is_some()
        {
            self.start_search(ctx);
        }
    }

    pub(crate) fn apply_selection(&mut self, ctx: &egui::Context, lib: &Library) -> Option<String> {
        self.apply_filter_picks(ctx, lib)
    }

    /// Put the selection's filter queries, expanded, into the Filter bar
    /// and run it. Returns the text to record in the history.
    pub(crate) fn apply_filter_picks(&mut self, ctx: &egui::Context, lib: &Library) -> Option<String> {
        match self.picks.expand(lib) {
            Ok(a) => {
                self.picks.error = None;
                self.mode = Mode::Query;
                self.pattern = a.exp.nfd.clone();
                let a = Arc::new(a);
                self.colors_exp = Some(a.clone());
                self.filter_exp = Some(a);
                self.start_search(ctx).then(|| self.pattern.clone())
            }
            Err(e) => {
                self.picks.error = Some(format!("Filter: {e}"));
                None
            }
        }
    }

    /// 🔍 on a query: replace the Search box with it, or add it (OR). When
    /// adding to typed text, the text becomes a query first, so nothing in
    /// the box is lost.
    pub(crate) fn search_for(&mut self, ctx: &egui::Context, lib: &Library, target: &Target, add: bool) {
        let mut terms: Vec<Term> = if add {
            match self.search.current_terms() {
                Some(t) => t.to_vec(),
                None => self.search.typed_term().into_iter().collect(),
            }
        } else {
            Vec::new()
        };
        match self.picks.search_term(lib, target, terms.len()) {
            Ok(t) => {
                terms.push(t);
                self.picks.error = None;
                self.search.mode = Mode::Query;
                self.search.pattern = SearchBox::text_of(&terms);
                self.search.terms = terms;
                self.run_search_box(ctx);
            }
            Err(e) => self.picks.error = Some(format!("Search: {e}")),
        }
    }

    /// A search chip's click: the box without its `i`-th query (OR'ed with
    /// the others), searched again; empty, the search is cleared.
    pub(crate) fn remove_search_term(&mut self, ctx: &egui::Context, i: usize) {
        let Some(terms) = self.search.current_terms() else { return };
        let mut terms = terms.to_vec();
        if i < terms.len() {
            terms.remove(i);
        }
        if terms.is_empty() {
            self.clear_search();
            return;
        }
        self.search.pattern = SearchBox::text_of(&terms);
        self.search.terms = terms;
        self.run_search_box(ctx);
    }

    /// What the Search box asks for: one query per picked library query, or
    /// the box's text as one query.
    pub(crate) fn build_search(&self) -> Result<ActiveSearch, String> {
        if let Some(terms) = self.search.current_terms() {
            let schema = self.file.as_ref().map(|f| f.schema()).unwrap_or_default();
            let include = terms
                .iter()
                .map(|t| {
                    Query::compile_in(&t.nfd, schema, &self.signals)
                        .map(Filter::Query)
                        .map_err(|e| format!("Search: {}: {e}", t.name))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let highlighters = include.iter().map(Filter::highlighter).collect();
            return Ok(ActiveSearch {
                set: SearchSet { include, exclude: vec![] },
                names: terms.iter().map(|t| t.name.clone()).collect(),
                colors: terms.iter().map(|t| t.color).collect(),
                highlighters,
            });
        }
        let schema = self.file.as_ref().map(|f| f.schema()).unwrap_or_default();
        let f = read_box(self.search.mode, &self.search.pattern, &self.search.options(), schema, &self.signals)
            .0
            .map_err(|e| format!("Search: {e}"))?;
        Ok(ActiveSearch {
            highlighters: vec![f.highlighter()],
            set: SearchSet { include: vec![f], exclude: vec![] },
            names: vec![self.search.pattern.clone()],
            colors: vec![library::palette(0)],
        })
    }

    /// Run the Search box (Enter, Find, or library picks).
    pub(crate) fn run_search_box(&mut self, ctx: &egui::Context) {
        if self.search.pattern.trim().is_empty() {
            self.clear_search();
            return;
        }
        match self.build_search() {
            Ok(a) => {
                self.session.set_search(Some(a.set.clone()));
                self.search.active = Some(Arc::new(a));
                self.kick(ctx);
            }
            Err(e) => self.status = e,
        }
    }

    /// Issue #16: the Clear button. Empties the Filter box, so the main
    /// view shows every line again (↑ in the box brings the text back).
    pub(crate) fn clear_filter(&mut self, ctx: &egui::Context) {
        self.pattern.clear();
        self.start_search(ctx);
    }

    pub(crate) fn clear_search(&mut self) {
        if let Some(i) = self.stage_jobs.iter().position(|(s, _, _)| *s == Stage::Search) {
            self.stage_jobs.remove(i).2.cancel();
        }
        self.session.set_search(None);
        self.search.active = None;
        self.search.shown = None;
        self.search.terms.clear();
        self.search.pattern.clear();
    }

    /// Work out (again) the whole-line colours: for the filter queries
    /// switched on, which kept lines each one matches (every line without
    /// a filter: issue #8, a selection of only signal queries). Runs after
    /// the filter result is in, and when a colour is switched on or off.
    pub(crate) fn recolor(&mut self, ctx: &egui::Context) {
        let set = self.colors_exp.clone().and_then(|a| {
            let (mut include, mut names, mut colors) = (Vec::new(), Vec::new(), Vec::new());
            for (i, p) in a.exp.parts.iter().enumerate() {
                if p.role == Role::Exclude || !self.picks.is_lit(a.keys[i]) {
                    continue;
                }
                let Ok(q) = Query::compile(a.exp.part_nfd(p)).and_then(|q| q.with_signals(&self.signals)) else {
                    continue;
                };
                include.push(Filter::Query(q));
                names.push(a.names[i].clone());
                colors.push(a.colors[i]);
            }
            (!include.is_empty()).then(|| ActiveSearch {
                set: SearchSet { include, exclude: vec![] },
                names,
                colors,
                highlighters: vec![],
            })
        });
        if let Some(i) = self.stage_jobs.iter().position(|(s, _, _)| *s == Stage::Colors) {
            self.stage_jobs.remove(i).2.cancel();
        }
        self.session.set_colors(set.as_ref().map(|a| a.set.clone()));
        if set.is_none() {
            self.colors_shown = None;
        }
        self.colors_set = set.map(Arc::new);
        self.kick(ctx);
    }

    /// This tab as a preset: the selection, parameters, the boxes' typed
    /// text (the Filter box as "the selection" when it holds the
    /// selection's expansion; the Search box only when typed), and the
    /// saved checks, lifecycles and signals on here, by name. `checks` and
    /// `saved` are what is saved, without the command line's (`--check`,
    /// `--signal`, `--lifecycle`: [`App::checks_to_save`]); a kind with
    /// nothing saved gets no line, so the preset leaves it as it is where
    /// it is used (review 2026-11-29 R9: an empty `checks` switched off
    /// every check made later, and 0.3.1 can't read the line).
    pub(crate) fn to_preset(&self, name: &str, checks: &nerka_core::check::Checks, saved: &Signals) -> Preset {
        let mut p = self.picks.to_preset(name);
        p.checks = checks
            .iter()
            .next()
            .is_some()
            .then(|| checks.iter().filter(|c| self.check_on(c)).map(|c| c.name().to_owned()).collect());
        let on = |life: bool| -> Option<Vec<String>> {
            let of_kind = || saved.iter().filter(move |d| d.as_lifecycle().is_some() == life);
            of_kind()
                .next()
                .is_some()
                .then(|| of_kind().filter(|d| self.signal_on(d)).map(|d| d.name().to_owned()).collect())
        };
        p.lifecycles = on(true);
        p.signals = on(false);
        p.filter = if self.filter_exp.as_ref().is_some_and(|a| a.exp.nfd == self.pattern) {
            Some(BoxText::Selection)
        } else if !self.pattern.trim().is_empty() {
            Some(BoxText::Typed { tag: self.filter_tag().to_owned(), text: self.pattern.trim().to_owned() })
        } else {
            None
        };
        p.search = (self.search.current_terms().is_none() && !self.search.pattern.trim().is_empty())
            .then(|| BoxText::Typed { tag: self.search.tag().to_owned(), text: self.search.pattern.trim().to_owned() });
        p
    }

    /// Use a preset: its selection replaces this tab's, then the Filter and
    /// Search boxes get its text and run; the checks and lifecycles it
    /// names are the ones on here (a name no longer saved is said). The
    /// command line's (`given`: `--check`, `--signal`, `--lifecycle`, lower
    /// case) stay on, as in `summary --preset` (review 2026-11-29 R9).
    pub(crate) fn use_preset(
        &mut self,
        ctx: &egui::Context,
        lib: &Library,
        p: &Preset,
        checks: &nerka_core::check::Checks,
        saved: &Signals,
        given: &std::collections::HashSet<String>,
    ) {
        use nerka_core::preset::names_on;
        let mut missing = Vec::new();
        let given_here = |n: &str| given.contains(&n.to_lowercase());
        if let Some(names) = &p.checks {
            let given_on = |n: &str| given_here(n) && checks.get(n).is_some_and(|c| self.check_on(c));
            let r = names_on(names, checks.iter().map(|c| c.name()), given_on);
            missing.extend(r.missing.iter().map(|n| format!("check {n}")));
            self.checks_on = Some(r.on.iter().map(|n| n.to_lowercase()).collect());
        }
        // Lifecycles and signals: the ones the preset names are on, the
        // others of that kind off; a kind it doesn't name stays as it is.
        if p.lifecycles.is_some() || p.signals.is_some() {
            let mut on: std::collections::HashSet<String> =
                saved.iter().filter(|d| self.signal_on(d)).map(|d| d.name().to_lowercase()).collect();
            for (names, life, what) in [(&p.lifecycles, true, "lifecycle"), (&p.signals, false, "signal")] {
                let Some(names) = names else { continue };
                let of_kind = || saved.iter().filter(move |d| d.as_lifecycle().is_some() == life);
                let given_on = |n: &str| given_here(n) && saved.get(n).is_some_and(|d| self.signal_on(d));
                let r = names_on(names, of_kind().map(|d| d.name()), given_on);
                for d in of_kind() {
                    on.remove(&d.name().to_lowercase());
                }
                on.extend(r.on.iter().map(|n| n.to_lowercase()));
                missing.extend(r.missing.iter().map(|n| format!("{what} {n}")));
            }
            self.signals_on = Some(on);
            self.choices_gen += 1;
        }
        self.picks.use_preset(lib, p);
        self.colors_exp = self.picks.expand(lib).ok().map(Arc::new);
        self.filter_exp = None;
        match &p.filter {
            Some(BoxText::Selection) => {
                let err = self.picks.error.take();
                self.apply_filter_picks(ctx, lib);
                self.picks.error = self.picks.error.take().or(err);
            }
            Some(BoxText::Typed { tag, text }) => {
                self.set_filter(tag, text);
                self.start_search(ctx);
            }
            None => {
                self.pattern.clear();
                self.start_search(ctx);
            }
        }
        match &p.search {
            Some(BoxText::Typed { tag, text }) => {
                self.search.terms.clear();
                self.search.set(tag, text);
                self.run_search_box(ctx);
            }
            _ => self.clear_search(),
        }
        self.preset = Some(p.name.clone());
        if !missing.is_empty() {
            self.status = format!("Preset '{}': not saved any more, left out: {}", p.name, missing.join(", "));
        }
    }

    /// The selection changed (a colour switched, a node added or edited):
    /// expand it again for the line colours and recolour. A selection that
    /// doesn't expand keeps the last colours.
    pub(crate) fn recolor_from(&mut self, ctx: &egui::Context, lib: &Library) {
        if let Ok(a) = self.picks.expand(lib) {
            self.colors_exp = Some(Arc::new(a));
        }
        self.recolor(ctx);
    }

    pub(crate) fn total_lines(&self) -> LineNo {
        self.file.as_ref().map_or(0, |f| f.line_count())
    }

    /// Rows of the main view: the lines the filter keeps, or all lines.
    pub(crate) fn main_rows(&self) -> u64 {
        self.result().map_or(self.total_lines(), |r| r.lines.len() as u64)
    }

    pub(crate) fn line_of_row(&self, row: u64) -> LineNo {
        match self.result() {
            Some(r) => r.lines.get(row as usize).copied().unwrap_or(0),
            None => row,
        }
    }

    /// The main-view row of `line`, or of the next kept line after it (the
    /// last one if there is none).
    pub(crate) fn row_of_line(&self, line: LineNo) -> u64 {
        match self.result() {
            Some(r) => (r.position_at_or_after(line) as u64).min((r.lines.len() as u64).saturating_sub(1)),
            None => line.min(self.total_lines().saturating_sub(1)),
        }
    }

    pub(crate) fn current_line(&self) -> LineNo {
        self.line_of_row(self.main_view.selected.unwrap_or(self.main_view.top))
    }

    /// Centre the main view on `line`, or the nearest kept line after it.
    pub(crate) fn goto_line(&mut self, line: LineNo) {
        let row = self.row_of_line(line);
        self.main_view.center_on(row, self.main_rows());
    }

    /// Jump to the next/previous search hit after the main view's cursor.
    pub(crate) fn jump_match(&mut self, forward: bool) {
        let Some((_, hits)) = self.search_hits() else { return };
        if hits.is_empty() {
            return;
        }
        let cur = self.current_line();
        let i = hits.position_at_or_after(if forward { cur + 1 } else { cur });
        let i = if forward { i.min(hits.len() - 1) } else { i.saturating_sub(1) };
        self.goto_line(hits.lines[i]);
        self.hits_view.select(i as u64, hits.len() as u64);
    }

    pub(crate) fn jump_bookmark(&mut self, forward: bool) {
        let cur = self.current_line();
        let next = if forward { self.bookmarks.next_after(cur) } else { self.bookmarks.prev_before(cur) };
        if let Some(l) = next {
            self.goto_line(l);
        }
    }

    /// `m`: the main view's current line; a new bookmark is named after
    /// text selected on it.
    pub(crate) fn toggle_bookmark(&mut self) {
        let line = self.current_line();
        let text = self.main_view.sel_text.clone().filter(|(r, _)| self.line_of_row(*r) == line).map(|(_, t)| t);
        self.toggle_bookmark_named(line, text.as_deref());
    }

    #[cfg(test)]
    pub(crate) fn toggle_bookmark_at(&mut self, line: LineNo) {
        self.toggle_bookmark_named(line, None);
    }

    /// Add or remove the bookmark on `line`; one added is named after
    /// `selected` (text selected on the line; owner, 2026-12-02), else
    /// `B<n>`.
    pub(crate) fn toggle_bookmark_named(&mut self, line: LineNo, selected: Option<&str>) {
        if self.file.is_none() {
            return;
        }
        let name = selected.and_then(|t| self.bookmarks.name_from_selection(t));
        let on = self.bookmarks.toggle(line);
        if let (true, Some(n)) = (on, &name) {
            self.bookmarks.set_name(line, n.clone());
        }
        self.status = match (on, name) {
            (true, Some(n)) => format!("Bookmark '{n}' added on line {}", line + 1),
            (true, None) => format!("Bookmark added on line {}", line + 1),
            (false, _) => format!("Bookmark removed from line {}", line + 1),
        };
        self.save_bookmarks();
    }

    /// The tab's signals on `line` for the line window: events (the line
    /// carries them) first, then the others' state there.
    ///
    /// `args` are the FIBEX catalog's arguments: a non-verbose message it
    /// describes lists all of its own arguments with their values, also
    /// those not used as signals.
    pub(crate) fn line_signals(&mut self, line: LineNo, args: &[nerka_core::Argument]) -> Vec<LineSignal> {
        self.line_signals_with(line, args, true)
    }

    /// `timing`: with the time in each state, which goes through all of a
    /// signal's events each time (review 2026-12-19, R13); the views' menu
    /// doesn't show it.
    fn line_signals_with(&mut self, line: LineNo, args: &[nerka_core::Argument], timing: bool) -> Vec<LineSignal> {
        let Some(file) = self.file.clone() else { return Vec::new() };
        let kept = self.result().cloned();
        let mut out: Vec<LineSignal> = Vec::new();
        for d in self.signals.iter() {
            let origin = if d.is_from_source() {
                "built in"
            } else if d.argument_index().is_some() {
                "FIBEX"
            } else if !d.queries().is_empty() {
                "query"
            } else {
                "saved"
            };
            let base = LineSignal {
                name: d.name().to_owned(),
                kind: d.kind().as_str(),
                origin,
                value: None,
                from: None,
                before: None,
                elapsed: None,
                remaining: None,
                lifecycle: d.as_lifecycle().is_some(),
            };
            if d.is_from_source() {
                let value = d
                    .source_value(&*file, line)
                    .map(|v| if d.is_source_line() { format!("{v}") } else { nerka_core::time::format_time(v, 6) });
                // Built in (`@time`, `@line`): a value on every line, no
                // state to compare with.
                let before = value.clone();
                out.push(LineSignal { from: value.as_ref().map(|_| line), value, before, ..base });
                continue;
            }
            let Some(series) = self.views.series(d, &*file, kept.as_ref(), self.signals_gen) else {
                out.push(LineSignal { value: Some("…".into()), ..base });
                continue;
            };
            match series.state(line) {
                Some((row, v)) => {
                    // An event here: what was held before it, to tell a
                    // change from the same value again (owner, 2026-11-25).
                    let before = series.received(line).and_then(|r| r.before).map(|b| d.format(b));
                    // Time in a state: lifecycles and enum states (a number
                    // changes too often to say much).
                    let states = base.lifecycle || d.kind() == nerka_core::SignalKind::Enum;
                    let (elapsed, remaining) = if timing && states {
                        let t = |v| d.timing(&series, &*file, line, v);
                        (t(nerka_core::SignalView::Elapsed), t(nerka_core::SignalView::Remaining))
                    } else {
                        (None, None)
                    };
                    out.push(LineSignal {
                        value: Some(d.format(v)),
                        from: Some(row),
                        before,
                        elapsed,
                        remaining,
                        ..base
                    })
                }
                None => out.push(base),
            }
        }
        // The message's own FIBEX arguments that aren't signals of the tab.
        let mid = file.schema().iter().position(|f| f.name == "mid").and_then(|id| match file.field(line, id) {
            Some(nerka_core::FieldValue::U64(m)) => u32::try_from(m).ok(),
            _ => None,
        });
        let ecu = file.schema().iter().position(|f| f.name == "ecu").and_then(|id| match file.field(line, id) {
            Some(nerka_core::FieldValue::Str(e)) => Some(String::from_utf8_lossy(&e).into_owned()),
            _ => None,
        });
        if let Some(mid) = mid {
            let own = args
                .iter()
                .filter(|a| a.mid == mid && a.ecu.as_ref().is_none_or(|e| Some(e) == ecu.as_ref()))
                .filter(|a| self.signals.get(&a.name).is_none());
            for a in own {
                let value = file.argument(line, a.index).map(|v| v.to_string());
                out.push(LineSignal {
                    name: a.name.clone(),
                    kind: a.ty.kind().as_str(),
                    origin: "FIBEX, not used",
                    from: value.as_ref().map(|_| line),
                    before: value.clone(),
                    value,
                    elapsed: None,
                    remaining: None,
                    lifecycle: false,
                });
            }
        }
        // Events first; otherwise the tab's order.
        out.sort_by_key(|s| s.from != Some(line));
        out
    }

    /// The signals shown above a view's lines, and what its menu lists
    /// while it is open on line `menu`. Only what is collected already: a
    /// signal still being collected shows once it is.
    pub(crate) fn signal_rows(
        &mut self,
        file: &dyn LogSource,
        args: &[nerka_core::Argument],
        menu: Option<LineNo>,
    ) -> SignalRows {
        let kept = self.result().cloned();
        let picked: Vec<_> = self.shown_signals.iter().filter_map(|n| self.signals.get(n).cloned()).collect();
        let rows = picked
            .into_iter()
            .filter_map(|d| self.views.series(&d, file, kept.as_ref(), self.signals_gen).map(|s| (d, s)))
            .collect();
        let menu = menu.map(|line| SignalMenu {
            signals: self.line_signals_with(line, args, false),
            shown: self.shown_signals.clone(),
        });
        SignalRows { rows, menu }
    }

    /// A choice in a view's **Show signals**, for both views. A FIBEX argument that
    /// isn't a signal of the tab yet becomes one, as plotting it does.
    pub(crate) fn show_signals(&mut self, choice: ShowSignals, args: &[nerka_core::Argument]) {
        let add = match choice {
            ShowSignals::None => {
                self.shown_signals.clear();
                return;
            }
            ShowSignals::Toggle(name) => match self.shown_signals.iter().position(|n| *n == name) {
                Some(i) => {
                    self.shown_signals.remove(i);
                    return;
                }
                None => vec![name],
            },
            ShowSignals::All(names) => names,
        };
        for name in add {
            if self.signals.get(&name).is_none() && !self.arg_picks.iter().any(|a| a.name == name) {
                let before = self.arg_picks.len();
                self.arg_picks.extend(args.iter().filter(|a| a.name == name).cloned());
                self.choices_gen += u64::from(self.arg_picks.len() > before);
            }
            if !self.shown_signals.contains(&name) {
                self.shown_signals.push(name);
            }
        }
    }

    /// Bookmark `line` with `note` (a bookmark already there gets the note).
    /// Bookmark `line` (from the plot): its note, and its name unless
    /// `name` is empty (a new one: the next free `B<n>`).
    pub(crate) fn set_bookmark(&mut self, line: LineNo, name: &str, note: String) {
        if !self.bookmarks.contains(line) {
            self.bookmarks.toggle(line);
        }
        self.bookmarks.set_note(line, note);
        if !name.is_empty() {
            self.bookmarks.set_name(line, name);
        }
        self.status = format!("Bookmark on line {}", line + 1);
        self.save_bookmarks();
    }

    /// Each file keeps its own sidecar, anchored on its own lines; a view
    /// of several maps lines.
    pub(crate) fn load_bookmarks(&self, file: &dyn LogSource) -> std::io::Result<Bookmarks> {
        Bookmarks::load_for_view(&self.paths, file)
    }

    /// The stamp of the view's sidecars (`<file>.nerka-marks`).
    pub(crate) fn marks_stamp_now(&self) -> sync::Stamp {
        let sidecars: Vec<PathBuf> = self.paths.iter().map(|p| Bookmarks::sidecar_path(p)).collect();
        sync::Stamp::of(&sidecars)
    }

    /// Another program changed the sidecars since they were last read or
    /// saved (an agent's `nerka marks --add`): its changes merged into the
    /// tab's bookmarks, three-way (`Bookmarks::merge`: where both changed
    /// one, the tab's stays). Returns what came in.
    pub(crate) fn take_in_marks(&mut self) -> nerka_core::bookmarks::Merged {
        let Some(file) = self.file.clone() else { return Default::default() };
        let now = self.marks_stamp_now();
        if self.marks_stamp.as_ref().is_some_and(|was| was.changed(&now).is_empty()) {
            return Default::default();
        }
        self.marks_stamp = Some(now);
        let Ok(theirs) = self.load_bookmarks(&*file) else { return Default::default() };
        let got = self.bookmarks.merge(&self.marks_base, &theirs);
        self.marks_base = theirs;
        if !got.is_empty() {
            self.marks_changed = true;
        }
        got
    }

    /// The focus came back: bookmarks another program added meanwhile are
    /// taken in and said in the status bar.
    pub(crate) fn follow_marks(&mut self) {
        let got = self.take_in_marks();
        if !got.is_empty() {
            self.status = format!("Bookmarks changed in the file meanwhile, taken in: {}", got.summary());
            // Ours had changes the file doesn't: keep both in the file.
            if self.bookmarks != self.marks_base {
                self.save_bookmarks();
            }
        }
    }

    pub(crate) fn save_bookmarks(&mut self) {
        // What another program wrote meanwhile isn't written over.
        let got = self.take_in_marks();
        if !got.is_empty() {
            self.status += &format!(" · taken in from the file meanwhile: {}", got.summary());
        }
        let Some(file) = self.file.clone() else { return };
        // Merged by time: each file's bookmarks on its own lines.
        let (marks, file) = match file.reordered() {
            Some(r) => (self.bookmarks.remapped(|row| r.line_of[row as usize]), r.inner),
            None => (self.bookmarks.clone(), &*file),
        };
        let res = match file.parts() {
            None => marks.save_for(&self.path, file),
            Some(parts) => {
                let files: Vec<(&Path, LineNo, LineNo, &dyn LogSource)> = self
                    .paths
                    .iter()
                    .zip(&parts)
                    .map(|(p, part)| (p.as_path(), part.first, part.source.line_count(), part.source.as_ref()))
                    .collect();
                marks.save_for_parts(&files)
            }
        };
        if let Err(e) = res {
            self.status = format!("Could not save bookmarks: {e}");
        }
        self.marks_base = self.bookmarks.clone();
        self.marks_stamp = Some(self.marks_stamp_now());
        self.marks_changed = true;
    }

    /// Status messages and context-menu actions from a log view.
    /// `hits`: the output is the search hits list's, else the main view's.
    pub(crate) fn view_output(&mut self, out: &ViewOutput, hits: bool, line_of_row: impl Fn(u64) -> LineNo) {
        if let Some((n, cut)) = out.copied {
            self.status = if cut {
                format!("Copied the first {n} lines (copy is limited to {n} lines)")
            } else {
                format!("Copied {n} line{}", if n == 1 { "" } else { "s" })
            };
        }
        if let Some(row) = out.toggle_bookmark {
            // Text selected on that row of that view names a new bookmark.
            let view = if hits { &self.hits_view } else { &self.main_view };
            let text = view.sel_text.clone().filter(|(r, _)| *r == row).map(|(_, t)| t);
            self.toggle_bookmark_named(line_of_row(row), text.as_deref());
        }
        if let Some(row) = out.detail
            && let Some(file) = &self.file
        {
            self.detail = LineDetail::of(&**file, line_of_row(row)).map(|d| LineDetail { in_hits: hits, ..d });
        }
        // An open line window follows the line selected in either view
        // (owner, 2026-10-24), keeping its Wrap setting.
        if let (Some(row), Some(d), Some(file)) = (out.moved_to, &self.detail, &self.file)
            && out.detail.is_none()
            && line_of_row(row) != d.line
            && let Some(next) = d.moved(&**file, line_of_row(row))
        {
            self.detail = Some(LineDetail { in_hits: hits, ..next });
        }
    }

    /// ↑ / ↓ in the line window: the next or previous line of the view it
    /// follows (the search hits, else the main view), which moves there too.
    pub(crate) fn step_detail(&mut self, down: bool) {
        let Some(d) = &self.detail else { return };
        let hits = self.search_hits().filter(|(_, h)| d.in_hits && !h.is_empty());
        let line = if let Some((_, hits)) = hits {
            let n = hits.len() as u64;
            let i = hits.position_at_or_after(d.line) as u64;
            let i = if down { (i + 1).min(n - 1) } else { i.saturating_sub(1) };
            self.hits_view.select(i, n);
            let line = hits.lines[i as usize];
            self.goto_line(line);
            line
        } else {
            let rows = self.main_rows();
            if rows == 0 {
                return;
            }
            let row = self.row_of_line(d.line);
            let row = if down { (row + 1).min(rows - 1) } else { row.saturating_sub(1) };
            self.main_view.select(row, rows);
            self.line_of_row(row)
        };
        if let Some(file) = &self.file
            && let Some(next) = self.detail.as_ref().and_then(|d| d.moved(&**file, line))
        {
            self.detail = Some(next);
        }
    }

    /// Returns true when the panel's close button was clicked.
    /// `notes`: where the notes show in the views (the app's setting).
    pub(crate) fn bookmarks_panel(&mut self, ui: &mut egui::Ui, file: &dyn LogSource, notes: &mut NoteMode) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            ui.heading("Bookmarks");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = close_button(ui).on_hover_text("Close panel").clicked();
            });
        });
        ui.horizontal(|ui| {
            ui.label("Notes in the views:").on_hover_text(
                "Where a bookmark's note shows next to its line. Column: a last column in tables (DLT);                  plain text logs show it on the line before.",
            );
            egui::ComboBox::from_id_salt("note-mode").selected_text(notes.label()).show_ui(ui, |ui| {
                for m in NoteMode::ALL {
                    ui.selectable_value(notes, m, m.label());
                }
            });
        });
        self.bookmarks_list(ui, file);
        close
    }

    pub(crate) fn bookmarks_list(&mut self, ui: &mut egui::Ui, file: &dyn LogSource) {
        ui.weak("m toggle · b / B next / prev");
        // An agent's annotations: kept apart until accepted (owner, 2026-11-24).
        let mut accept_all = false;
        let waiting = self.bookmarks.annotations();
        if waiting > 0 {
            ui.horizontal(|ui| {
                ui.colored_label(view::ANNOTATION_COLOR, format!("{} {waiting}", view::ANNOTATION_GLYPH));
                ui.label(if waiting == 1 { "annotation by an agent" } else { "annotations by an agent" });
                accept_all = ui
                    .small_button("✔ Accept all")
                    .on_hover_text("Make every annotation your bookmark (names and notes kept)")
                    .clicked();
            });
        }
        ui.separator();
        if self.bookmarks.is_empty() {
            ui.weak("No bookmarks yet.");
            return;
        }
        let mut accept = None;
        let mut jump = None;
        let mut edits: Vec<(LineNo, String)> = Vec::new();
        let mut remove = None;
        let mut rename = None;
        let mut fold = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (line, name, note) in self.bookmarks.iter_named() {
                let open = self.marks_open.contains(&line);
                // Right-to-left, as the note row below: the name field takes
                // the width left after the link and the fold button, so it
                // grows with the panel (issue #5).
                let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tip = if open { "Fold the line" } else { "Show the whole line" };
                    if ui.small_button(if open { "▾" } else { "▸" }).on_hover_text(tip).clicked() {
                        fold = Some(line);
                    }
                    if ui.link(format!("line {}", line + 1)).on_hover_text("Go to the line").clicked() {
                        jump = Some(line);
                    }
                    if self.bookmarks.is_unsure(line) {
                        ui.colored_label(ui.visuals().warn_fg_color, "?").on_hover_text(UNSURE_MARK);
                    }
                    if let Some(by) = self.bookmarks.author(line) {
                        if ui
                            .small_button("✔")
                            .on_hover_text("Accept: make it your bookmark (name and note kept)")
                            .clicked()
                        {
                            accept = Some(line);
                        }
                        ui.colored_label(view::ANNOTATION_COLOR, view::ANNOTATION_GLYPH).on_hover_text(format!(
                            "An annotation by {by} (nerka marks --add): an agent's finding, not yours until accepted"
                        ));
                    }
                    // The name (the plot shows it); edited in place.
                    let mut text = match &self.mark_rename {
                        Some((l, t)) if *l == line => t.clone(),
                        _ => name.to_owned(),
                    };
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(ui.available_width()),
                    );
                    if r.changed() {
                        self.mark_rename = Some((line, text));
                    }
                    if r.lost_focus() && self.mark_rename.as_ref().is_some_and(|(l, _)| *l == line) {
                        rename = self.mark_rename.take();
                    }
                    r.on_hover_text("The bookmark's name (the plot shows it); type to rename");
                });
                // The line wrapped to two rows ("…" if longer); unfolded, all
                // of it. Wrapping uses the width the panel has, so it never
                // makes the panel grow.
                let text = bookmark_text(&file.line_text(line).unwrap_or_default());
                let font = egui::FontId::monospace(11.5);
                let mut job = egui::text::LayoutJob::single_section(
                    text,
                    egui::TextFormat { font_id: font, color: ui.visuals().weak_text_color(), ..Default::default() },
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: ui.available_width(),
                    max_rows: if open { usize::MAX } else { BOOKMARK_ROWS },
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let r = ui.add(egui::Label::new(job).sense(egui::Sense::click()));
                if r.on_hover_text(if open { "Click to fold" } else { "Click to show the whole line" }).clicked() {
                    fold = Some(line);
                }
                // Right-to-left so the note field takes exactly the width left
                // after the button. A guessed width overshoots by the item
                // spacing, and a resizable panel grows to fit its content
                // every frame until it fills the window.
                let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui).on_hover_text("Remove").clicked() {
                        remove = Some(line);
                    }
                    let mut text = note.to_owned();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut text).hint_text("note…").desired_width(ui.available_width()),
                    );
                    if r.changed() {
                        edits.push((line, text));
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some(l) = fold
            && !self.marks_open.remove(&l)
        {
            self.marks_open.insert(l);
        }
        let changed = !edits.is_empty() || rename.is_some() || remove.is_some() || accept.is_some() || accept_all;
        if accept_all {
            let n = self.bookmarks.accept_all();
            self.status = format!("{n} annotation{} accepted as your bookmarks", if n == 1 { "" } else { "s" });
        }
        if let Some(l) = accept
            && self.bookmarks.accept(l)
        {
            self.status = format!("Annotation on line {} accepted as your bookmark", l + 1);
        }
        for (l, t) in edits {
            self.bookmarks.set_note(l, t);
        }
        if let Some((l, t)) = rename {
            // Left empty: a free name again.
            self.bookmarks.set_name(l, t);
        }
        if let Some(l) = remove {
            self.bookmarks.toggle(l);
        }
        if changed {
            self.save_bookmarks();
        }
        if let Some(l) = jump {
            self.goto_line(l);
        }
    }

    /// The Filter bar at the top. Returns the filter that was applied, if
    /// one started.
    pub(crate) fn filter_bar(
        &mut self,
        ui: &mut egui::Ui,
        focus_search: &mut bool,
        history: &SearchHistory,
    ) -> Option<(&'static str, String)> {
        let mut searched = None;
        ui.horizontal(|ui| {
            let (mut go, mut clear) = (false, false);
            ui.add_enabled_ui(!history.is_empty(), |ui| {
                ui.menu_button("🕘", |ui| {
                    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                        for (tag, pattern) in history.iter() {
                            let label = egui::RichText::new(format!("{tag:<5}  {pattern}")).monospace();
                            if ui.add(egui::Button::new(label).wrap_mode(egui::TextWrapMode::Truncate)).clicked() {
                                // Fills the box only; Enter or Search runs it.
                                self.set_filter(tag, pattern);
                                *focus_search = true;
                                ui.close();
                            }
                        }
                    });
                })
                .response
                .on_hover_text("Recent filters (or ↑ / ↓ in the box)");
            });
            ui.label(RichText::new("Filter").strong())
                .on_hover_text("Decides which lines the main view shows; Enter applies it");
            // Mode and checkboxes only change how the box is read; only
            // Enter or the Filter button runs it.
            if mode_combo(ui, "filter-mode", &mut self.mode) {
                self.picked_mode = self.mode;
            }
            let hint = match self.mode {
                Mode::Auto => "filter: text, or level >= ERROR AND timeout — Enter to apply",
                Mode::Text if self.options.fixed_string => "filter: lines to keep (text) — Enter to apply",
                Mode::Text => "filter: lines to keep (regex) — Enter to apply",
                Mode::Query => "filter: level >= ERROR AND raw ~ /SSL/ — Enter to apply",
            };
            // Right to left: buttons first, the text box takes what is left,
            // so the row never grows wider than the panel.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                go |= ui.button("Filter").on_hover_text("Show only the matching lines in the main view").clicked();
                let on = self.result().is_some() || self.session.is_busy(Stage::Filter);
                clear = ui
                    .add_enabled(on, egui::Button::new("Clear"))
                    .on_hover_text("Show every line again (↑ in the box brings the filter back)")
                    .clicked();
                if self.mode != Mode::Query {
                    ui.checkbox(&mut self.options.invert, "Invert");
                    ui.checkbox(&mut self.options.case_insensitive, "Ignore case")
                        .on_hover_text("For the text; a /regex/ or \"string\" written out says itself");
                }
                if self.mode != Mode::Query {
                    let mut regex = !self.options.fixed_string;
                    if ui.checkbox(&mut regex, "Regex").changed() {
                        self.options.fixed_string = !regex;
                    }
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.pattern)
                        .hint_text(hint)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(ui.available_width()),
                );
                if *focus_search {
                    r.request_focus();
                    *focus_search = false;
                }
                let tag = self.filter_tag();
                if let Some((tag, p)) = recall::keys(ui, &r, &mut self.filter_recall, history, (tag, &self.pattern)) {
                    self.set_filter(&tag, &p);
                }
                go |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            if clear {
                self.clear_filter(ui.ctx());
            } else if go && self.start_search(ui.ctx()) {
                searched = Some((self.filter_tag(), self.pattern.clone()));
            }
        });
        if let Some(a) = self.filter_exp.clone().filter(|a| a.exp.nfd == self.pattern) {
            let picks = &self.picks;
            let lines = expansion_lines(&a, &|k| picks.is_lit(k));
            if let Some(ChipClick::Lit(key)) = chips_view(ui, &lines, &mut self.chips_open) {
                self.picks.toggle_lit(key);
                self.recolor(ui.ctx());
            }
        } else {
            let schema = self.file.as_ref().map(|f| f.schema()).unwrap_or_default();
            let sig = (&self.signals, self.signals_gen);
            let preview = self.filter_preview.get(self.mode, &self.pattern, &self.options, schema, sig);
            if preview_ui(ui, &preview) {
                self.mode = Mode::Text;
                self.options.fixed_string = true;
                if self.start_search(ui.ctx()) {
                    searched = Some((self.filter_tag(), self.pattern.clone()));
                }
            }
        }
        searched
    }

    /// The Search box and the list of its hits (bottom panel). Returns the
    /// search that was run from the box, to record in its history. `args`:
    /// the FIBEX catalog's arguments ([`Self::line_signals`]).
    pub(crate) fn search_panel(
        &mut self,
        ui: &mut egui::Ui,
        file: &dyn LogSource,
        history: &SearchHistory,
        args: &[nerka_core::Argument],
    ) -> Option<(&'static str, String)> {
        let searched = self.search_row(ui, history);
        ui.add_space(2.0);
        let (search_hits, line_colors) = (self.search_hits(), self.line_colors());
        let marks = search_hits.as_ref().map(|(a, h)| SearchMarks {
            hits: h,
            colors: &a.colors,
            highlighters: &a.highlighters,
        });
        let lines = line_colors.as_ref().map(|(a, h)| SearchMarks { hits: h, colors: &a.colors, highlighters: &[] });
        if let Some((_, hits)) = search_hits.clone() {
            let row = self.hits_view.selected.filter(|_| self.hits_view.menu_open);
            let menu = row.and_then(|r| hits.lines.get(r as usize).copied());
            let signals = self.signal_rows(file, args, menu);
            let out = log_view(
                ui,
                "hits",
                &mut self.hits_view,
                hits.len() as u64,
                &|row| hits.lines[row as usize],
                file,
                &mut self.columns,
                &Highlight {
                    highlighter: None,
                    bookmarks: Some(&self.bookmarks),
                    search: marks.as_ref(),
                    // The filter queries' line colours, as in the main view.
                    lines: lines.as_ref(),
                    notes: self.notes,
                    lifecycles: None,
                    in_hits: false,
                    signals: Some(&signals),
                },
            );
            self.view_output(&out, true, |row| hits.lines[row as usize]);
            if let Some(choice) = out.show_signals {
                self.show_signals(choice, args);
            }
            // Selecting a hit (a click, the keys) moves the main view to it;
            // only then: a hit selected earlier doesn't pull the main view
            // back (it still has the focus while a click there is pressed).
            let picked = out.clicked.or(out.moved_to);
            if let Some(row) = picked {
                let line = hits.lines[row as usize];
                if self.current_line() != line {
                    self.goto_line(line);
                }
            }
        } else {
            ui.weak(if self.result().is_some() {
                "No search. Type in the Search box to find lines among the filtered ones."
            } else {
                "No search. Type in the Search box to find lines."
            });
            // Fill the pane: panels remember their content size.
            ui.allocate_space(ui.available_size());
        }
        searched
    }

    /// The Search box, under the Filter box: same modes, Enter runs it.
    /// Returns the search it ran, to record in the history.
    pub(crate) fn search_row(&mut self, ui: &mut egui::Ui, history: &SearchHistory) -> Option<(&'static str, String)> {
        let mut go = false;
        let mut clear = false;
        ui.horizontal(|ui| {
            ui.label("🔍").on_hover_text(
                "Search the lines in the main view; hits are listed below and coloured, n / N jump between them",
            );
            ui.add_enabled_ui(!history.is_empty(), |ui| {
                ui.menu_button("🕘", |ui| {
                    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                        for (tag, pattern) in history.iter() {
                            let label = egui::RichText::new(format!("{tag:<5}  {pattern}")).monospace();
                            if ui.add(egui::Button::new(label).wrap_mode(egui::TextWrapMode::Truncate)).clicked() {
                                // Fills the box only; Enter or Find runs it.
                                self.search.set(tag, pattern);
                                ui.close();
                            }
                        }
                    });
                })
                .response
                .on_hover_text("Recent searches (or ↑ / ↓ in the box)");
            });
            if mode_combo(ui, "search-mode", &mut self.search.mode) {
                self.search.picked = self.search.mode;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                go |= ui.button("Find").clicked();
                clear = ui.add_enabled(self.search.active.is_some(), egui::Button::new("Clear")).clicked();
                if self.search.mode != Mode::Query {
                    ui.checkbox(&mut self.search.ignore_case, "Ignore case");
                }
                if self.search.mode != Mode::Query {
                    ui.checkbox(&mut self.search.regex, "Regex")
                        .on_hover_text("Text, and Auto's plain words, as a regex (mix with NFD: /…/)");
                }
                let hint = match self.search.mode {
                    Mode::Auto => "search: text, or level >= ERROR AND timeout — Enter to find",
                    Mode::Text => "search: lines to find among the filtered ones — Enter to find",
                    Mode::Query => "NFD query, or tick queries in the library — Enter to find",
                };
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.search.pattern)
                        .hint_text(hint)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(ui.available_width()),
                );
                let tag = self.search.tag();
                let pattern = self.search.pattern.clone();
                if let Some((tag, p)) = recall::keys(ui, &r, &mut self.search.recall, history, (tag, &pattern)) {
                    self.search.set(&tag, &p);
                }
                go |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
        });
        let mut searched = None;
        if clear {
            self.clear_search();
        } else if go {
            self.run_search_box(ui.ctx());
            if self.search.active.is_some() {
                searched = Some((self.search.tag(), self.search.pattern.clone()));
            }
        }
        if let Some(terms) = self.search.current_terms() {
            let lines = term_lines(terms);
            if let Some(ChipClick::Remove(i)) = chips_view(ui, &lines, &mut self.chips_open) {
                self.remove_search_term(ui.ctx(), i);
            }
        } else {
            let schema = self.file.as_ref().map(|f| f.schema()).unwrap_or_default();
            let s = &mut self.search;
            let preview = s.preview.get(s.mode, &s.pattern, &s.options(), schema, (&self.signals, self.signals_gen));
            if preview_ui(ui, &preview) {
                self.search.mode = Mode::Text;
                self.search.regex = false;
                self.run_search_box(ui.ctx());
                if self.search.active.is_some() {
                    searched = Some((self.search.tag(), self.search.pattern.clone()));
                }
            }
        }
        searched
    }

    /// The main view. `args`: the FIBEX catalog's arguments
    /// ([`Self::line_signals`]).
    pub(crate) fn main_panel(&mut self, ui: &mut egui::Ui, file: &dyn LogSource, args: &[nerka_core::Argument]) {
        let (search_hits, line_colors) = (self.search_hits(), self.line_colors());
        let marks = search_hits.as_ref().map(|(a, h)| SearchMarks {
            hits: h,
            colors: &a.colors,
            highlighters: &a.highlighters,
        });
        let lines = line_colors.as_ref().map(|(a, h)| SearchMarks { hits: h, colors: &a.colors, highlighters: &[] });
        let result = self.result().cloned();
        let line_of_row = |row: u64| match &result {
            Some(r) => r.lines[row as usize],
            None => row,
        };
        let rows = self.main_rows();
        let boundaries = self.lifecycle_boundaries(file);
        let menu = self.main_view.menu_open.then(|| self.current_line());
        let signals = self.signal_rows(file, args, menu);
        // Records: the filter's matches highlighted, so a folded record
        // shows the line it matched on (owner, 2026-11-25).
        let filter_marks =
            (file.file_line(0).is_some()).then(|| self.session.filter().map(|f| f.highlighter())).flatten();
        let out = log_view(
            ui,
            "main",
            &mut self.main_view,
            rows,
            &line_of_row,
            file,
            &mut self.columns,
            &Highlight {
                // Every row matches the filter: only search hits are
                // coloured, but inside a record what the filter matched.
                highlighter: filter_marks.as_ref(),
                bookmarks: Some(&self.bookmarks),
                search: marks.as_ref(),
                lines: lines.as_ref(),
                notes: self.notes,
                lifecycles: Some(boundaries.as_slice()),
                in_hits: search_hits.is_some(),
                signals: Some(&signals),
            },
        );
        self.view_output(&out, false, line_of_row);
        if let Some(row) = out.in_hits {
            self.show_in_hits(line_of_row(row));
        }
        if let Some(choice) = out.show_signals {
            self.show_signals(choice, args);
        }
    }

    /// Select `line` in the search results, or the next hit after it (the
    /// main view's **Show in search results**); the status says which.
    pub(crate) fn show_in_hits(&mut self, line: LineNo) {
        let Some((_, hits)) = self.search_hits() else { return };
        let i = hits.position_at_or_after(line);
        if i >= hits.len() {
            self.status = format!("No search hit at line {} or after it", line + 1);
            return;
        }
        self.hits_view.select(i as u64, hits.len() as u64);
        let at = hits.lines[i];
        self.status = if at == line {
            format!("Line {} in the search results: hit {} of {}", line + 1, i + 1, hits.len())
        } else {
            format!("Line {} isn't a hit: the next one, line {} (hit {} of {})", line + 1, at + 1, i + 1, hits.len())
        };
    }

    /// Where the tab's lifecycles start (found already), for the view; made
    /// again only when they change (a trace can have tens of thousands:
    /// making them each frame took ~10 ms).
    pub(crate) fn lifecycle_boundaries(&mut self, file: &dyn LogSource) -> Arc<Vec<view::Boundary>> {
        let found: Vec<_> = self.signals.lifecycles().filter_map(|d| d.cached(file)).collect();
        let key: Vec<usize> = found.iter().map(|l| Arc::as_ptr(l) as usize).collect();
        if let Some((k, b)) = &self.boundaries
            && *k == key
        {
            return b.clone();
        }
        let mut out = Vec::new();
        for (def, l) in self.signals.lifecycles().filter_map(|d| d.cached(file).map(|l| (d, l))) {
            for (i, life) in l.lives.iter().enumerate() {
                let bad = i > 0 && l.lives[i - 1].outcome.is_bad();
                out.push(view::Boundary { line: life.first, label: format!("{} #{}", def.name(), life.number), bad });
            }
        }
        out.sort_by_key(|b| b.line);
        out.dedup_by_key(|b| b.line);
        let out = Arc::new(out);
        self.boundaries = Some((key, out.clone()));
        out
    }
}

/// Why a bookmark shows a `?`.
pub(crate) const UNSURE_MARK: &str = "Not found where it was saved: the file changed, or a capture was read with other \
                           ports. It stays on its old row, which may be another line now. Edit its name or note \
                           to keep it here, or remove it.";

/// Rows of a bookmark's line shown while it is folded.
pub(crate) const BOOKMARK_ROWS: usize = 2;

/// Characters of a bookmark's line shown at most (unfolded).
pub(crate) const BOOKMARK_CHARS: usize = 2000;

/// A bookmarked line for the panel: tabs (DLT columns) as spaces, cut at
/// [`BOOKMARK_CHARS`].
pub(crate) fn bookmark_text(line: &str) -> String {
    let mut s: String = line.chars().take(BOOKMARK_CHARS).map(|c| if c == '\t' { ' ' } else { c }).collect();
    if line.chars().nth(BOOKMARK_CHARS).is_some() {
        s.push('…');
    }
    s
}
