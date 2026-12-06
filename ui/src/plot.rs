//! The signal plot: one lane per plotted signal on the tab's time axis
//! (`docs/dev/sources-and-signals.md` → "What a signal is"). A number is drawn
//! as its state, a step line; an enum as coloured bands. Each lane can show
//! its events (when the value was received). The cursor is the current
//! line. Wheel zooms, drag pans, double-click shows everything, a click
//! goes to the nearest event; right-clicking a lane's name sets its y axis
//! and its markers (horizontal lines at chosen values: limits, thresholds).
//! Time cursors (owner: like a logic analyzer) are vertical lines placed
//! with a right-click in the plot and dragged; the time between neighbours
//! is shown (Δt). Bookmarks are cursors too (owner): a line at their line's
//! time with their note, measured like the others; the plot's right-click
//! menu bookmarks the nearest event's line with a note.
//! The plot can move to a window of its own and back, and be closed (its
//! lanes are kept for when it is shown again). A plot has no name until it
//! is kept by one (Keep: this session, Save: on disk), so any tab can switch
//! to it (`nerka_core::plot`, `crate::plots`); New plot starts a blank one.
//! A lane whose signal the tab doesn't have stays, named above the lanes.
//!
//! Drawn with egui's painter (no plot crate). The lanes' data and what a
//! frame draws of them (one step per pixel column, read from a summary
//! when there are more points than pixels) are in core
//! (`nerka_core::plot::lane`); a signal's lanes are kept until its events
//! or the clock change.

use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};
use nerka_core::plot::lane::{Band, Lane};
use nerka_core::plot::{Lane as LaneLayout, PlotLayout};
pub use nerka_core::plot::{Marker, YAxis};
use nerka_core::{Clock, LineNo, LogSource, SignalDef, SignalKind, SignalSeries, Signals, time::format_time};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// A tab's plot state, shared with the plot's own window (which paints in a
/// pass of its own).
pub type SharedPlot = Arc<Mutex<PlotState>>;

/// The plot state, also after a panic while it was held.
pub fn lock(p: &SharedPlot) -> MutexGuard<'_, PlotState> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the plot's own window draws, set by the main window every frame,
/// and what it asks back (read by the main window's next frame).
///
/// The window is a *deferred* egui viewport: it paints in its own pass.
/// An immediate one (painted inside the main window's frame, switching the
/// shared OpenGL context back and forth) crashed NVIDIA's OpenGL driver
/// when it was maximized (owner, 2026-10-24).
#[derive(Default)]
pub struct Detached {
    pub input: Option<WindowInput>,
    /// The window's own cache of filtered events.
    views: crate::signals::Views,
    pub out: Output,
    /// The window was closed (its ✖).
    pub closed: bool,
    /// The theme the window last drew with.
    theme: Option<egui::ThemePreference>,
    /// Where the window was, for opening it there again.
    pub placed: Placement,
    /// `--screenshot`: the window's picture goes here once it is drawn.
    pub shoot: Option<Arc<Mutex<Option<egui::ColorImage>>>>,
}

/// Where the plot's window was last: maximized (remembered between runs),
/// else its position and size (this run only: a monitor may be gone by the
/// next).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub maximized: Option<bool>,
    pub pos: Option<egui::Pos2>,
    pub size: Option<egui::Vec2>,
}

impl Placement {
    /// Record what the window reports (nothing while it is minimized).
    pub fn update(&mut self, info: &egui::ViewportInfo) {
        if info.minimized == Some(true) {
            return;
        }
        if let Some(m) = info.maximized {
            self.maximized = Some(m);
        }
        if info.maximized == Some(false) && info.fullscreen != Some(true) {
            self.pos = info.outer_rect.map(|r| r.min).or(self.pos);
            self.size = info.inner_rect.map(|r| r.size()).or(self.size);
        }
    }

    /// A new window where this one was, at its size when not maximized
    /// (maximized once it is shown: `show_plot_window` in main.rs).
    pub fn builder(&self) -> egui::ViewportBuilder {
        let b = egui::ViewportBuilder::default().with_inner_size(self.size.unwrap_or(egui::vec2(1100.0, 460.0)));
        match self.pos {
            Some(p) => b.with_position(p),
            None => b,
        }
    }
}

pub struct WindowInput {
    pub plot: SharedPlot,
    pub signals: Signals,
    pub generation: u64,
    pub file: Arc<dyn LogSource>,
    pub cursor: LineNo,
    pub kept: Option<Arc<nerka_core::SearchResult>>,
    pub bookmarks: Vec<Bookmark>,
    pub saved: Vec<SavedPlot>,
}

/// What the plot's own window shows of its input, to compare between the
/// main window's frames: the window repaints only when it changed. Every
/// frame of a window costs all its pixels, and on a CPU renderer (Mesa's
/// llvmpipe) hovering the main window repainted the plot too, doubling the
/// cost (owner's measurements, 2026-11-06). The window repaints itself for
/// its own input.
#[derive(PartialEq)]
pub struct WindowKey {
    plot: usize,
    layout: PlotLayout,
    name: Option<String>,
    cursors: Vec<f64>,
    range: Option<(f64, f64)>,
    built: bool,
    generation: u64,
    file: (usize, LineNo),
    cursor: LineNo,
    kept: usize,
    bookmarks: Vec<Bookmark>,
    saved: Vec<SavedPlot>,
}

impl WindowInput {
    pub fn key(&self) -> WindowKey {
        let p = lock(&self.plot);
        WindowKey {
            plot: Arc::as_ptr(&self.plot) as usize,
            layout: p.layout(""),
            name: p.name.clone(),
            cursors: p.cursors.clone(),
            range: p.range,
            built: p.data.is_some(),
            generation: self.generation,
            file: (Arc::as_ptr(&self.file) as *const () as usize, self.file.line_count()),
            cursor: self.cursor,
            kept: self.kept.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            bookmarks: self.bookmarks.clone(),
            saved: self.saved.clone(),
        }
    }
}

/// A kept plot, as the plot's list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedPlot {
    pub name: String,
    /// Kept for this session only (not on disk).
    pub session: bool,
    /// The tab has changes to it that aren't kept (its current plot, or a
    /// draft it switched away from).
    pub changed: bool,
}

/// What the plot's list and menu ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum PlotAction {
    /// Switch to the kept plot of this name, or to this tab's draft of it
    /// (the current one's changes stay a draft of this tab).
    Use(String),
    /// Keep this plot by a new name; `store` writes it to disk too.
    Keep { name: String, store: bool },
    /// A blank plot instead: no lanes, no name (the current one's changes
    /// stay a draft of this tab).
    Blank,
    /// Write the current plot to its kept entry, for this session only.
    Update,
    /// Write the current plot to its kept entry and its file.
    Save,
    /// Drop this tab's changes to the current plot: back to it as kept.
    Revert,
    /// Delete the kept plot of this name (and its file).
    Delete(String),
}

/// A bookmark of the tab, as the plot shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub line: LineNo,
    pub name: String,
    pub note: String,
    /// An agent's annotation, not accepted yet: drawn apart, with its own
    /// checkbox.
    pub annotation: bool,
}

impl Bookmark {
    /// The tab's bookmarks, in line order.
    pub fn all(marks: &nerka_core::Bookmarks) -> Vec<Self> {
        marks
            .iter_named()
            .map(|(line, name, note)| Self {
                line,
                name: name.to_owned(),
                note: note.to_owned(),
                annotation: marks.is_annotation(line),
            })
            .collect()
    }
}

/// Paint the plot's own window (the deferred viewport's callback).
pub fn window_ui(ui: &mut egui::Ui, shared: &Mutex<Detached>) {
    let mut d = shared.lock().unwrap_or_else(|e| e.into_inner());
    let Detached { input, views, out, closed, theme, placed, shoot } = &mut *d;
    // egui tells the window's frame (title bar) the theme at the end of a
    // pass, and the frame takes it at the window's next pass: draw one more
    // after a change, else the frame stays a theme behind.
    let now = ui.ctx().options(|o| o.theme_preference);
    if *theme != Some(now) {
        *theme = Some(now);
        ui.ctx().request_repaint();
    }
    ui.ctx().input(|i| placed.update(i.viewport()));
    let Some(i) = input else {
        // Its tab reads its files again (Reload): the window stays.
        egui::CentralPanel::default().show(ui, |ui| {
            ui.centered_and_justified(|ui| ui.label("Reading the files…"));
        });
        *closed |= ui.input(|i| i.viewport().close_requested());
        return;
    };
    let mut series_of = |def: &SignalDef| views.series(def, &*i.file, i.kept.as_ref(), i.generation);
    let src = Source {
        signals: &i.signals,
        generation: i.generation,
        file: &*i.file,
        cursor: i.cursor,
        kept: i.kept.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
        series_of: &mut series_of,
        in_window: true,
        bookmarks: &i.bookmarks,
        saved: &i.saved,
        owned: Some(i.file.clone()),
    };
    let mut plot = lock(&i.plot);
    let o = egui::CentralPanel::default().show(ui, |ui| plot_panel(ui, &mut plot, src)).inner;
    drop(plot);
    if let Some(slot) = shoot.take() {
        crate::shot::request_into(ui.ctx(), slot);
    }
    out.goto = o.goto.or(out.goto);
    out.toggle_window |= o.toggle_window;
    out.bookmark = o.bookmark.or(out.bookmark.take());
    out.plots = o.plots.or(out.plots.take());
    out.close |= o.close;
    *closed |= ui.input(|i| i.viewport().close_requested());
    let asked = out.goto.is_some() || out.toggle_window || out.bookmark.is_some() || out.plots.is_some();
    if asked || out.close || *closed {
        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
    }
}

/// Which signals are plotted and how, per tab.
#[derive(Default)]
pub struct PlotState {
    /// The plot is shown (closed: its lanes are kept).
    pub shown: bool,
    /// The kept plot this is (`crate::plots`), if any.
    pub name: Option<String>,
    /// A name being typed to keep this plot by.
    naming: Option<String>,
    /// Delete was clicked once for this kept plot.
    confirm_delete: Option<String>,
    /// Plotted signals, in lane order.
    pub plotted: Vec<String>,
    /// Each plotted signal's colour (a palette slot, given when first
    /// drawn), so moving a lane keeps its colour.
    colors: HashMap<String, usize>,
    /// Width of the lane names' column; 0: the default (`GUTTER`).
    gutter: f32,
    /// A lane being dragged by its name to a new place, and where it goes
    /// (applied at the next frame: `(from, to)` in lane order).
    drag_lane: Option<usize>,
    reorder: Option<(usize, usize)>,
    /// A signal taken out of the plot from its lane's menu (applied at the
    /// next frame, as `reorder`).
    remove: Option<String>,
    /// A picture of the whole plot being taken (all lanes, scrolling).
    capture: Option<Capture>,
    /// Lanes that show their events.
    pub events: std::collections::HashSet<String>,
    /// This tab's unkept changes to kept plots, by name, for the session: a
    /// kept plot changes only on Keep or Save (owner, 2026-11-09: U5), and
    /// switching back shows the draft (`crate::plots`).
    pub drafts: HashMap<String, nerka_core::plot::PlotLayout>,
    /// Visible x range; none: everything.
    range: Option<(f64, f64)>,
    /// Lanes' y axes (absent: [`YAxis::All`]).
    pub y: HashMap<String, YAxis>,
    /// Lanes' markers: horizontal lines at chosen values.
    pub markers: HashMap<String, Vec<Marker>>,
    /// Time cursors (A, B, C… in the order placed), x values.
    pub cursors: Vec<f64>,
    /// The cursor being dragged, and where the context menu was opened.
    drag_cursor: Option<usize>,
    /// Where the drag began: a pan or a cursor follows the pointer from
    /// there.
    drag_from: Option<DragFrom>,
    menu_x: Option<f64>,
    /// The change of a signal nearest to where the menu was opened (its x,
    /// lane and line), offered for a cursor and a bookmark.
    menu_snap: Option<(f64, String, LineNo)>,
    /// The event nearest to where the menu was opened: its line and lane.
    menu_row: Option<(LineNo, String)>,
    /// The name and note typed in the menu for a bookmark.
    bookmark_name: String,
    bookmark_note: String,
    /// Bookmarks aren't drawn.
    pub hide_bookmarks: bool,
    /// An agent's annotations aren't drawn (not kept with the plot: a
    /// kept plot's file would need a new format for it).
    pub hide_annotations: bool,
    /// How far the lanes are scrolled down, in points (more lanes than fit).
    scroll: f32,
    /// The scrollbar is being dragged.
    drag_scroll: bool,
    /// Lanes, built for (signals generation, the filter result).
    data: Option<((u64, usize), PlotData)>,
    /// Each plotted signal's lanes and what they were built from: a change
    /// elsewhere (another lane, a filter that doesn't touch the signal)
    /// keeps them (review 2026-11-14, P2).
    lane_cache: HashMap<String, (LaneKey, Vec<Arc<Lane>>)>,
    /// Lanes being built on a thread.
    lane_job: Option<LaneJob>,
    /// Tests: lanes with more points than this go on a thread.
    thread_from: Option<usize>,
    /// Lane jobs started (tests: one per change, not one per frame).
    jobs_started: usize,
}

/// What a signal's lanes were built from: its definition, its events and
/// the clock (with the clock signal's events).
struct LaneKey {
    spec: String,
    series: Arc<SignalSeries>,
    clock: String,
    clock_series: Option<SignalSeries>,
}

/// A drag's start: the pointer's x, the x range and the dragged cursor's x
/// then. Each frame puts the view (or the cursor) where the whole drag so
/// far takes it: adding each frame's step lost the steps finer than an f64
/// holds at a time like 1.8e9 s (0.24 µs), and zoomed in far the view
/// stopped panning.
#[derive(Debug, Clone, Copy)]
struct DragFrom {
    px: f32,
    range: (f64, f64),
    cursor: f64,
}

/// Never narrower than this x span.
const MIN_SPAN: f64 = 1e-9;

/// The narrowest x span over `w` points around `range`: a point is at least
/// one step of an f64 there (times since 1970 in seconds: 0.24 µs, about
/// 0.15 ms over 650 points). Narrower, the times in view are a few f64
/// values: the view jumped between them, and a drag couldn't move it.
fn min_span((x0, x1): (f64, f64), w: f64) -> f64 {
    let mag = x0.abs().max(x1.abs());
    let step = if mag.is_finite() { f64::from_bits(mag.to_bits() + 1) - mag } else { 0.0 };
    (step * w).max(MIN_SPAN)
}

/// `range` zoomed by `f` (below 1: in) around `at`, not narrower than
/// `min`: there `at` stays where it is in the view, and a view at the limit
/// stays as it is. (Before, a zoom past the limit was drawn for a frame and
/// dropped on the next: the view jumped on every notch.)
fn zoom_range((x0, x1): (f64, f64), at: f64, f: f64, min: f64) -> (f64, f64) {
    let (a, b) = (at - (at - x0) * f, at + (x1 - at) * f);
    if b - a >= min {
        return (a, b);
    }
    if f >= 1.0 || x1 - x0 <= min * 1.01 {
        return (x0, x1);
    }
    let k = ((at - x0) / (x1 - x0)).clamp(0.0, 1.0);
    let a = at - min * k;
    (a, a + min)
}

impl LaneKey {
    fn same(&self, other: &LaneKey) -> bool {
        let clock_same = match (&self.clock_series, &other.clock_series) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_as(b),
            _ => false,
        };
        self.spec == other.spec && self.clock == other.clock && clock_same && self.series.same_as(&other.series)
    }
}

impl PlotState {
    /// How many lanes the plot shows now (tests).
    #[cfg(test)]
    pub fn lane_count(&self) -> usize {
        self.data.as_ref().map_or(0, |(_, d)| d.lanes.len())
    }

    pub fn is_plotted(&self, name: &str) -> bool {
        self.plotted.iter().any(|n| n == name)
    }

    pub fn toggle(&mut self, name: &str) {
        match self.plotted.iter().position(|n| n == name) {
            Some(i) => {
                self.plotted.remove(i);
            }
            None => {
                self.plotted.push(name.to_owned());
                self.shown = true;
            }
        }
        self.data = None;
    }

    /// The lanes and their settings, to keep by `name`.
    pub fn layout(&self, name: &str) -> PlotLayout {
        let lanes = self
            .plotted
            .iter()
            .map(|n| LaneLayout {
                signal: n.clone(),
                events: self.events.contains(n),
                y: self.y.get(n).copied().unwrap_or_default(),
                markers: self.markers.get(n).cloned().unwrap_or_default(),
            })
            .collect();
        PlotLayout {
            name: name.to_owned(),
            lanes,
            names_width: (self.gutter > 0.0).then_some(self.gutter),
            hide_bookmarks: self.hide_bookmarks,
        }
    }

    /// Show `p` instead: its lanes and their settings. The time cursors and
    /// the zoom stay (they belong to the file).
    pub fn apply(&mut self, p: &PlotLayout) {
        self.plotted = p.lanes.iter().map(|l| l.signal.clone()).collect();
        self.events = p.lanes.iter().filter(|l| l.events).map(|l| l.signal.clone()).collect();
        self.y = p.lanes.iter().filter(|l| l.y != YAxis::All).map(|l| (l.signal.clone(), l.y)).collect();
        self.markers =
            p.lanes.iter().filter(|l| !l.markers.is_empty()).map(|l| (l.signal.clone(), l.markers.clone())).collect();
        self.gutter = p.names_width.unwrap_or(0.0);
        self.hide_bookmarks = p.hide_bookmarks;
        self.name = Some(p.name.clone());
        self.shown = true;
        self.scroll = 0.0;
        self.data = None;
    }

    /// A blank plot: no lanes and no name (the time cursors and the zoom
    /// stay: they belong to the file).
    pub fn blank(&mut self) {
        self.apply(&PlotLayout::default());
        self.name = None;
    }
}

struct PlotData {
    lanes: Vec<Arc<Lane>>,
    /// The plotted lifecycles' starts, in the order plotted.
    lives: Vec<LifeMarks>,
    /// x range of all events.
    full: (f64, f64),
    is_time: bool,
    /// Plotted signals that can't be (their lifecycle failed, a field the
    /// file hasn't): name and why. Left out, said in red; the rest drawn
    /// (owner, 2026-11-25: one such signal kept the whole plot waiting).
    failed: Vec<(String, String)>,
}

/// Where a plotted lifecycle's lifecycles start, sorted by x (worked out
/// once, not per frame: a trace can have tens of thousands).
struct LifeMarks {
    name: String,
    xs: Vec<f64>,
    numbers: Vec<u32>,
    rows: Vec<LineNo>,
    /// The lifecycle before it ended badly (red).
    bad: Vec<bool>,
}

impl LifeMarks {
    fn of(name: &str, l: &nerka_core::lifecycle::Lifecycles, x_of: impl Fn(LineNo) -> Option<f64>) -> LifeMarks {
        let mut v: Vec<(f64, u32, LineNo, bool)> = l
            .lives
            .iter()
            .enumerate()
            .filter_map(|(i, life)| {
                let bad = i > 0 && l.lives[i - 1].outcome.is_bad();
                x_of(life.first).map(|x| (x, life.number, life.first, bad))
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        LifeMarks {
            name: name.to_owned(),
            xs: v.iter().map(|m| m.0).collect(),
            numbers: v.iter().map(|m| m.1).collect(),
            rows: v.iter().map(|m| m.2).collect(),
            bad: v.iter().map(|m| m.3).collect(),
        }
    }
}

/// The y range a lane shows: its values' range `(lo, hi)` widened to its
/// markers (fitted axes only; a fixed axis is what it says).
fn with_markers((lo, hi): (f64, f64), markers: &[Marker]) -> (f64, f64) {
    markers.iter().fold((lo, hi), |(lo, hi), m| (lo.min(m.value), hi.max(m.value)))
}

/// What the plot asks the tab to do.
#[derive(Default)]
pub struct Output {
    pub goto: Option<LineNo>,
    /// Move the plot to its own window, or back.
    pub toggle_window: bool,
    /// Bookmark this line (added, or changed): its name (empty: the one it
    /// has, or the next free `B<n>`) and note.
    pub bookmark: Option<(LineNo, String, String)>,
    /// The kept plots' list or menu was used.
    pub plots: Option<PlotAction>,
    /// The plot was closed (its ✖).
    pub close: bool,
}

const GUTTER: f32 = 120.0;
/// How near (points) a change of a signal is offered for a cursor.
const SNAP_PX: f32 = 12.0;
const GUTTER_MIN: f32 = 60.0;
/// A row of the strip above the lanes (tags, Δt).
const MARK_ROW: f32 = 17.0;
/// Rows the tags stack in, at most (more on one x share the last).
const MAX_TAG_ROWS: usize = 4;
/// Width of a character of the lane names (monospace 11), and room kept for
/// the y labels beside them.
const CHAR_W: f32 = 6.7;
const Y_LABELS_W: f32 = 36.0;
const AXIS_H: f32 = 18.0;
const LANE_MAX: f32 = 110.0;
/// Lanes are never lower than this (name, events and y labels fit); more
/// lanes than fit scroll.
const LANE_MIN: f32 = 52.0;
const SCROLLBAR_W: f32 = 6.0;

/// Build the lanes, or say why they can't be built yet. A signal's lanes
/// built before from the same events on the same clock are reused; the
/// others are built in parallel (`nerka_core::plot::lane`).
/// Lanes to build: (signal name, definition, events).
type LaneWork = Vec<(String, Arc<SignalDef>, Arc<SignalSeries>)>;

/// Builds lanes on the clock (with its time signal's events): now, or
/// `None` while they are built elsewhere.
type LaneBuilder<'a> = dyn FnMut(LaneWork, &Clock, Option<SignalSeries>) -> Option<Vec<Vec<Lane>>> + 'a;

/// What the plot says while its lanes are built on a thread.
const BUILDING: &str = "Building the plot's lanes…";

/// Lanes with more points than this are built on a thread of their own
/// (review 2026-11-14: 0.3 s at first, 0.15 s for a 10 M-point lane, on the
/// UI thread).
const BUILD_ON_A_THREAD: usize = 1_000_000;

/// A [`LaneBuilder`] that builds them here, now.
fn build_here(
    file: &dyn LogSource,
) -> impl FnMut(LaneWork, &Clock, Option<SignalSeries>) -> Option<Vec<Vec<Lane>>> + '_ {
    move |todo, clock, clock_series| {
        let refs: Vec<(&str, &SignalDef, &SignalSeries)> =
            todo.iter().map(|(n, d, s)| (n.as_str(), &**d, &**s)).collect();
        Some(nerka_core::plot::lane::lanes_of_all(&refs, file, clock, clock_series.as_ref()))
    }
}

/// Lanes being built on a thread: for which signals (and their events'
/// identity), and the job.
pub(crate) struct LaneJob {
    key: LaneJobKey,
    job: crate::job::Job<Vec<Vec<Lane>>>,
}

/// What a lane job builds: the signals (name, definition, events) and the
/// clock. Compared by content: the plot gets its events in a new `Arc`
/// every frame (owner, 2026-11-15: by address, nearly every frame looked
/// like new work and started another job; dozens a second overflowed a
/// worker's stack).
struct LaneJobKey {
    lanes: Vec<(String, String, Arc<SignalSeries>)>,
    clock: String,
    clock_series: Option<SignalSeries>,
}

impl LaneJobKey {
    fn same(&self, other: &LaneJobKey) -> bool {
        let clock_same = match (&self.clock_series, &other.clock_series) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_as(b),
            _ => false,
        };
        self.clock == other.clock
            && clock_same
            && self.lanes.len() == other.lanes.len()
            && self.lanes.iter().zip(&other.lanes).all(|(a, b)| a.0 == b.0 && a.1 == b.1 && a.2.same_as(&b.2))
    }
}

fn build(
    state: &PlotState,
    cache: &mut HashMap<String, (LaneKey, Vec<Arc<Lane>>)>,
    signals: &Signals,
    file: &dyn LogSource,
    clock: &Clock,
    series_of: &mut dyn FnMut(&SignalDef) -> Option<Arc<SignalSeries>>,
    builder: &mut LaneBuilder<'_>,
) -> Result<PlotData, String> {
    let clock_series = match clock {
        Clock::Signal(d) => Some(d.cached_series(file).ok_or("Collecting the time signal's events…")?),
        _ => None,
    };
    let clock_name = match clock {
        Clock::Signal(d) => d.spec(),
        c => c.describe(),
    };
    let x_of = |row: LineNo| clock.at(file, clock_series.as_ref(), row);
    // Every lane's events first: a lane still being collected leaves the
    // plot as it is, before any lane is built (review 2026-11-14, P2a: the
    // lanes before it were built and thrown away on every try).
    enum Ready {
        Events(Arc<SignalSeries>),
        Lives(Arc<nerka_core::lifecycle::Lifecycles>),
    }
    let mut ready = Vec::new();
    let mut failed = Vec::new();
    for name in &state.plotted {
        let Some(def) = signals.get(name) else { continue };
        // Failed for good (its lifecycle, or a field this file hasn't):
        // left out and said, not waited for; the others are plotted.
        if let Some(e) = def.failed(file).or_else(|| def.bind(file.schema()).err().map(|e| e.msg)) {
            failed.push((name.clone(), e));
            continue;
        }
        let r = match def.as_lifecycle() {
            Some(life) => Ready::Lives(life.cached(file).ok_or("Finding lifecycles…")?),
            None => Ready::Events(series_of(def).ok_or("Collecting events…")?),
        };
        ready.push((name, def, r));
    }
    // A plotted lifecycle is a line where each starts, no lane (owner,
    // 2026-11-07: lifecycles on and off in the plot): its span counts.
    let mut life_span = (f64::INFINITY, f64::NEG_INFINITY);
    let mut wanted = Vec::new();
    let mut life_marks = Vec::new();
    for (name, def, r) in ready {
        match r {
            Ready::Lives(lives) => {
                if let Some(first) = lives.lives.first() {
                    let last = file.line_count().saturating_sub(1);
                    for x in [x_of(first.first), x_of(last)].into_iter().flatten() {
                        life_span = (life_span.0.min(x), life_span.1.max(x));
                    }
                }
                life_marks.push(LifeMarks::of(def.name(), &lives, x_of));
            }
            Ready::Events(series) => {
                let key =
                    LaneKey { spec: def.spec(), series, clock: clock_name.clone(), clock_series: clock_series.clone() };
                wanted.push((name, def, key));
            }
        }
    }
    // The lanes not built yet for what they show now, in parallel.
    let missing: Vec<_> =
        wanted.iter().filter(|(name, _, key)| !cache.get(*name).is_some_and(|(k, _)| k.same(key))).collect();
    let todo: Vec<(String, Arc<SignalDef>, Arc<SignalSeries>)> =
        missing.iter().map(|(name, def, key)| (name.to_string(), Arc::clone(def), key.series.clone())).collect();
    // Built here or on a thread (big ones): until then, the plot as it was.
    let built = if todo.is_empty() { Some(Vec::new()) } else { builder(todo, clock, clock_series.clone()) };
    let Some(built) = built else { return Err(BUILDING.to_owned()) };
    let built: Vec<(String, Vec<Arc<Lane>>)> = missing
        .iter()
        .zip(built)
        .map(|((name, _, _), lanes)| ((*name).clone(), lanes.into_iter().map(Arc::new).collect()))
        .collect();
    let mut keys: HashMap<&String, LaneKey> = HashMap::new();
    let mut lanes = Vec::new();
    for (name, _, key) in wanted {
        keys.insert(name, key);
    }
    for (name, built) in built {
        let key = keys.remove(&name).expect("wanted");
        cache.insert(name, (key, built));
    }
    // Only what is plotted stays.
    cache.retain(|name, _| state.plotted.contains(name));
    for name in &state.plotted {
        if let Some((_, l)) = cache.get(name).filter(|_| signals.get(name).is_some_and(|d| d.as_lifecycle().is_none()))
        {
            lanes.extend(l.iter().cloned());
        }
    }
    let full = lanes
        .iter()
        .filter(|l| !l.xs.is_empty())
        .fold(life_span, |(lo, hi), l| (lo.min(l.xs[0]), hi.max(l.xs[l.xs.len() - 1])));
    let full = if full.0 < full.1 {
        full
    } else if full.0.is_finite() {
        (full.0 - 1.0, full.0 + 1.0)
    } else {
        (0.0, 1.0)
    };
    Ok(PlotData { lanes, lives: life_marks, full, is_time: clock.is_time(), failed })
}

/// What a plot is drawn from: the tab's signals (`generation` changes
/// whenever they do), the file, the current line, the filter result
/// (`kept`, an identity: filtered signals' events change with it) and
/// each signal's events as shown.
pub struct Source<'a> {
    pub signals: &'a Signals,
    pub generation: u64,
    pub file: &'a dyn LogSource,
    pub cursor: LineNo,
    pub kept: usize,
    pub series_of: &'a mut dyn FnMut(&SignalDef) -> Option<Arc<SignalSeries>>,
    /// Drawn in a window of its own.
    pub in_window: bool,
    /// The tab's bookmarks.
    pub bookmarks: &'a [Bookmark],
    /// The kept plots, to switch between.
    pub saved: &'a [SavedPlot],
    /// `file`, owned: big lanes are built on a thread of their own with it
    /// (none: built here, as tests do).
    pub owned: Option<Arc<dyn LogSource>>,
}

pub fn plot_panel(ui: &mut egui::Ui, state: &mut PlotState, src: Source<'_>) -> Output {
    let Source { signals, generation, file, cursor, kept, series_of, in_window, bookmarks, saved, owned } = src;
    let mut out = Output::default();
    if let Some((from, to)) = state.reorder.take() {
        let names: Vec<String> =
            state.data.as_ref().map(|(_, d)| d.lanes.iter().map(|l| l.signal.clone()).collect()).unwrap_or_default();
        move_lane(&mut state.plotted, &names, from, to);
        state.data = None;
    }
    if let Some(signal) = state.remove.take()
        && state.is_plotted(&signal)
    {
        state.toggle(&signal);
    }
    let panel = ui.max_rect();
    ui.horizontal(|ui| {
        // ✖ first, at the right, so it stays in view however narrow. In
        // its own window the window's ✖ closes the plot: one close only
        // (owner, 2026-11-12).
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !in_window {
                let tip = "Close the plot (its lanes are kept: 📈 Plot in the Signals panel shows it again)";
                out.close = crate::close_button(ui).on_hover_text(tip).clicked();
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some(a) = plots_list(ui, state, saved) {
                    out.plots = Some(a);
                }
                let (label, tip) = if in_window {
                    ("⧉ Dock", "Put the plot back into the main window, under the views")
                } else {
                    ("⧉ Own window", "Move the plot into a window of its own")
                };
                out.toggle_window = ui.small_button(label).on_hover_text(tip).clicked();
                if ui.small_button("📷").on_hover_text("Screenshot of the plot to the clipboard").clicked() {
                    state.capture = Some(Capture { back_to: state.scroll, settle: 2, ..Default::default() });
                    state.scroll = 0.0;
                }
                let fit = ui.add_enabled(state.range.is_some(), egui::Button::new("↔ Fit").small());
                if fit.on_hover_text("Show the whole x range (also: double-click the plot)").clicked() {
                    state.range = None;
                }
                ui.weak(format!("x: {}", Clock::of(file, signals).describe())).on_hover_text(
                    "The file's own time, else the first signal of kind time that has events, else line numbers",
                );
                // The help is a hover, so the row never gets wider than the panel.
                let mut show = !state.hide_bookmarks;
                if ui.checkbox(&mut show, "🔖").on_hover_text("Show the bookmarks (with their notes) as cursors").changed() {
                    state.hide_bookmarks = !show;
                }
                if bookmarks.iter().any(|b| b.annotation) {
                    let mut show = !state.hide_annotations;
                    let tip = "Show an agent's annotations (nerka marks --add, not accepted yet) as cursors";
                    if ui.checkbox(&mut show, crate::view::ANNOTATION_GLYPH).on_hover_text(tip).changed() {
                        state.hide_annotations = !show;
                    }
                }
                ui.weak("ℹ").on_hover_text(
                    "Wheel: zoom (over the lane names: scroll). Drag: pan, up and down through the lanes (drag a time cursor to move it). Double-click: everything. Click: go to the \
                     nearest event. Right-click: place or remove time cursors (Δt between them). Right-click a lane's \
                     name: its y axis, markers, order, or remove it.",
                );

            });
        });
    });
    if let Some(a) = naming_row(ui, state, saved) {
        out.plots = Some(a);
    }
    if state.plotted.is_empty() {
        ui.weak("Nothing plotted in this tab yet: tick a signal in the Signals panel (📈 Signals).");
        return out;
    }
    // Lanes whose signal this tab doesn't have (a plot kept in another tab):
    // they stay, so they are drawn once a signal of that name is, and are
    // named here.
    let missing: Vec<String> = state.plotted.iter().filter(|n| signals.get(n).is_none()).cloned().collect();
    if !missing.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Not in this tab:").on_hover_text(
                "These lanes' signals aren't defined here (another tab's selection, or a FIBEX argument of \
                 files not loaded). They are drawn once a signal of that name is.",
            );
            for n in &missing {
                if ui.small_button(format!("@{n} ✖")).on_hover_text("Take the lane out of this plot").clicked() {
                    state.toggle(n);
                }
            }
        });
    }
    let clock = Clock::of(file, signals);
    let clock_series = match &clock {
        Clock::Signal(d) => d.cached_series(file),
        _ => None,
    };
    // Bookmarks as cursors: their line's x, name and note.
    // Each kind behind its own checkbox.
    let marks: Vec<BookmarkCursor> = bookmarks
        .iter()
        .filter(|b| if b.annotation { !state.hide_annotations } else { !state.hide_bookmarks })
        .filter_map(|b| {
            Some(BookmarkCursor {
                line: b.line,
                name: b.name.clone(),
                note: b.note.clone(),
                x: clock.at(file, clock_series.as_ref(), b.line)?,
                annotation: b.annotation,
            })
        })
        .collect();
    if !state.cursors.is_empty() || !marks.is_empty() {
        ui.horizontal_wrapped(|ui| ui.monospace(cursor_summary(&state.cursors, &marks, clock.is_time())));
    }
    let key = (generation, kept);
    if state.data.as_ref().is_none_or(|(k, _)| *k != key) {
        let mut cache = std::mem::take(&mut state.lane_cache);
        let mut job = state.lane_job.take();
        let limit = state.thread_from.unwrap_or(BUILD_ON_A_THREAD);
        let mut jobs_started = 0;
        let ctx = ui.ctx().clone();
        let mut here = build_here(file);
        // Big lanes on a thread of their own, the window stays responsive.
        let mut builder = |todo: LaneWork, clock: &Clock, clock_series: Option<SignalSeries>| {
            let points: usize = todo.iter().map(|(_, _, s)| s.len()).sum();
            let Some(owned) = owned.clone().filter(|_| points > limit) else {
                job = None;
                return here(todo, clock, clock_series);
            };
            let key = LaneJobKey {
                lanes: todo.iter().map(|(n, d, s)| (n.clone(), d.spec(), s.clone())).collect(),
                clock: match clock {
                    Clock::Signal(d) => d.spec(),
                    c => c.describe(),
                },
                clock_series: clock_series.clone(),
            };
            // One job at a time: while it runs, a change waits for it.
            if let Some(j) = &job {
                match j.job.poll() {
                    crate::job::Poll::Running => return None,
                    crate::job::Poll::Done(Ok(lanes), _) if j.key.same(&key) => {
                        job = None;
                        return Some(lanes);
                    }
                    // Not built there (cancelled): here, then.
                    crate::job::Poll::Done(Err(_), _) if j.key.same(&key) => {
                        job = None;
                        return here(todo, clock, clock_series);
                    }
                    // Built for what was plotted before: dropped.
                    crate::job::Poll::Done(..) => job = None,
                }
            }
            let clock = clock.clone();
            let work = crate::job::Job::background(&ctx, move |_| {
                let refs: Vec<(&str, &SignalDef, &SignalSeries)> =
                    todo.iter().map(|(n, d, s)| (n.as_str(), &**d, &**s)).collect();
                Ok(nerka_core::plot::lane::lanes_of_all(&refs, &*owned, &clock, clock_series.as_ref()))
            });
            job = Some(LaneJob { key, job: work });
            jobs_started += 1;
            None
        };
        let built = build(state, &mut cache, signals, file, &clock, series_of, &mut builder);
        state.lane_job = job;
        state.jobs_started += jobs_started;
        state.lane_cache = cache;
        match built {
            Ok(d) => state.data = Some((key, d)),
            // Built on a thread: the plot as it was until then.
            Err(why) if why == BUILDING && state.data.is_some() => {
                busy(ui, &why);
            }
            // What is waited for ends with "…"; anything else failed.
            Err(why) if !why.ends_with('…') => {
                state.data = None;
                ui.colored_label(ui.visuals().error_fg_color, why);
                return out;
            }
            Err(why) => {
                state.data = None;
                busy(ui, &why);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return out;
            }
        }
    }
    let Some((_, data)) = &state.data else { return out };
    for (name, why) in &data.failed {
        ui.colored_label(ui.visuals().error_fg_color, format!("✖ @{name} not plotted: {why}"))
            .on_hover_text("Fix or remove it in 📈 Signals; the other signals are plotted");
    }
    if !data.is_time {
        ui.weak("No time in this file: plotted by line number. Define a signal of kind time to plot by time.");
    }

    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let gutter = if state.gutter > 0.0 { state.gutter } else { GUTTER }.min((rect.width() / 2.0).max(GUTTER_MIN));
    // The strip for the cursors' and bookmarks' tags (rows: tags at the same
    // or nearly the same x stack) and the Δt between them (a row below),
    // above the lanes. The rows are counted in the view before this frame's
    // zoom or pan; a change shows on the next frame.
    let tagged = state.cursors.len() + marks.len();
    let tag_rows = if tagged == 0 {
        0
    } else {
        let (left, right) = (rect.min.x + gutter, rect.max.x - 8.0);
        let (x0, x1) = state.range.unwrap_or(data.full);
        let tags = tags_in_view(&state.cursors, &marks, (x0, x1), |x| {
            left + ((x - x0) / (x1 - x0) * (right - left) as f64) as f32
        });
        tag_rows_of(ui, &tags, MAX_TAG_ROWS).iter().max().map_or(1, |r| r + 1)
    };
    // The Δt row, and a row below for each label too long for its span.
    let dt_rows = if tagged > 1 {
        let (left, right) = (rect.min.x + gutter, rect.max.x - 8.0);
        let (x0, x1) = state.range.unwrap_or(data.full);
        let to_px = |x: f64| left + ((x - x0) / (x1 - x0) * (right - left) as f64) as f32;
        let labels = dt_labels(ui, &placed_of(&state.cursors, &marks), (x0, x1), to_px, (left, right), data.is_time);
        1 + labels.iter().filter_map(|l| l.row).max().unwrap_or(0)
    } else {
        0
    };
    let strip_h = MARK_ROW * (tag_rows + dt_rows) as f32;
    let plot = Rect::from_min_max(
        pos2(rect.min.x + gutter, rect.min.y + strip_h),
        pos2(rect.max.x - 8.0, rect.max.y - AXIS_H),
    );
    let strip = Rect::from_min_max(pos2(plot.min.x, rect.min.y), pos2(plot.max.x, plot.min.y));
    if plot.width() < 20.0 || plot.height() < 10.0 {
        return out;
    }
    // The names' column: drag its edge to widen it, double-click to fit the
    // longest name (owner, 2026-10-25).
    let edge = Rect::from_min_max(pos2(plot.min.x - 3.0, plot.min.y), pos2(plot.min.x + 3.0, plot.max.y));
    let edge_r = ui.interact(edge, ui.scope_id().with("names-edge"), Sense::click_and_drag());
    if edge_r.hovered() || edge_r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
    }
    if edge_r.dragged() {
        state.gutter = (gutter + edge_r.drag_delta().x).clamp(GUTTER_MIN, (rect.width() / 2.0).max(GUTTER_MIN));
    }
    if edge_r.double_clicked() {
        let longest = data.lanes.iter().map(|l| l.name.chars().count() + 1).max().unwrap_or(0);
        state.gutter =
            (longest as f32 * CHAR_W + Y_LABELS_W + 8.0).clamp(GUTTER_MIN, (rect.width() / 2.0).max(GUTTER_MIN));
    }
    edge_r.on_hover_text("Drag: widen the names. Double-click: fit the longest name.");
    // Lanes share the height, between LANE_MIN and LANE_MAX; more than fit
    // scroll (wheel over the names, or the scrollbar).
    let n = data.lanes.len().max(1) as f32;
    let lane_h = (plot.height() / n).clamp(LANE_MIN, LANE_MAX);
    let max_scroll = (n * lane_h - plot.height()).max(0.0);
    let bar = Rect::from_min_max(pos2(rect.max.x - SCROLLBAR_W - 1.0, plot.min.y), pos2(rect.max.x - 1.0, plot.max.y));
    let thumb = (max_scroll > 0.0).then(|| {
        let h = (plot.height() * plot.height() / (n * lane_h)).max(20.0);
        let top = bar.min.y + (bar.height() - h) * state.scroll.min(max_scroll) / max_scroll;
        Rect::from_min_size(pos2(bar.min.x, top), vec2(SCROLLBAR_W, h))
    });
    if let Some(thumb) = thumb {
        let r = ui.interact(bar, ui.scope_id().with("lanes-scrollbar"), Sense::click_and_drag());
        if r.drag_started() {
            state.drag_scroll = true;
        }
        if r.dragged() && state.drag_scroll {
            state.scroll += r.drag_delta().y * max_scroll / (bar.height() - thumb.height()).max(1.0);
        } else if r.clicked()
            && let Some(p) = r.interact_pointer_pos()
        {
            // A page up or down.
            state.scroll += if p.y < thumb.min.y { -plot.height() } else { plot.height() };
        }
        if r.drag_stopped() {
            state.drag_scroll = false;
        }
    }
    state.scroll = state.scroll.clamp(0.0, max_scroll);
    // ----- a picture of all the lanes -----
    if let Some(c) = &mut state.capture {
        ui.ctx().request_repaint();
        let got = c.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(part) = got {
            c.parts.push(part);
            c.scrolls.push(state.scroll);
            c.waiting = false;
            if state.scroll >= max_scroll - 0.5 {
                let (top, bottom) = (plot.min.y - panel.min.y, plot.max.y - panel.min.y);
                let ppp = ui.ctx().pixels_per_point();
                if let Some(all) = crate::shot::stitch(&c.parts, &c.scrolls, top, bottom, ppp) {
                    crate::shot::deliver(ui.ctx(), all);
                }
                state.scroll = c.back_to.min(max_scroll);
                state.capture = None;
            } else {
                state.scroll = (state.scroll + plot.height()).min(max_scroll);
                c.settle = 2;
            }
        } else if !c.waiting {
            if c.settle > 0 {
                c.settle -= 1;
            } else {
                crate::shot::request_part(ui.ctx(), panel, c.pending.clone());
                c.waiting = true;
            }
        }
    }
    let capturing = state.capture.is_some();
    let (mut x0, mut x1) = state.range.unwrap_or(data.full);
    let w = plot.width() as f64;
    let to_px = |x: f64, x0: f64, x1: f64| plot.min.x + ((x - x0) / (x1 - x0) * w) as f32;

    // ----- input -----
    if response.double_clicked() {
        state.range = None;
        (x0, x1) = data.full;
    }
    // A drag that starts on a time cursor moves it; elsewhere it pans.
    let cursor_px: Vec<f32> = state.cursors.iter().map(|&c| to_px(c, x0, x1)).collect();
    let near_cursor = |p: Pos2| {
        ((strip.min.y..=plot.max.y).contains(&p.y))
            .then(|| cursor_px.iter().position(|&c| (c - p.x).abs() <= 5.0))
            .flatten()
    };
    if response.hover_pos().and_then(near_cursor).is_some() || state.drag_cursor.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if response.drag_started() {
        // Where the press began: egui starts a drag only after some movement.
        let origin = ui.input(|i| i.pointer.press_origin());
        state.drag_cursor = origin.and_then(near_cursor);
        let cursor = state.drag_cursor.map_or(0.0, |i| state.cursors[i]);
        state.drag_from = origin.map(|p| DragFrom { px: p.x, range: (x0, x1), cursor });
    }
    // The change of a signal nearest to a right-click (the lane under the
    // pointer, else any lane), within a few pixels: the menu offers it
    // besides the click's own x (owner, 2026-11-20: snapping by itself kept
    // cursors from going where they were put).
    let snap = |x: f64, p: Pos2, (x0, x1, scroll): (f64, f64, f32)| -> Option<(f64, String, LineNo)> {
        let tol = SNAP_PX as f64 * (x1 - x0) / w;
        let under = (plot.y_range().contains(p.y) && !data.lanes.is_empty())
            .then(|| lane_at(p.y, plot.min.y, lane_h, scroll, data.lanes.len()));
        let lanes: Vec<&Lane> = match under {
            Some(k) => vec![&*data.lanes[k]],
            None => data.lanes.iter().map(|l| &**l).collect(),
        };
        snap_to_change(&lanes, x, tol)
    };
    if response.dragged() {
        // From where the drag began (`DragFrom`), not this frame's step.
        let moved = state.drag_from.zip(response.interact_pointer_pos()).map(|(from, p)| {
            let (a, b) = from.range;
            (from, (p.x - from.px) as f64 * (b - a) / w)
        });
        match (state.drag_cursor, moved) {
            (Some(i), Some((from, dx))) => state.cursors[i] = from.cursor + dx,
            (Some(_), None) => {}
            (None, moved) => {
                if let Some((from, dx)) = moved
                    && (dx != 0.0 || state.range.is_some())
                {
                    (x0, x1) = (from.range.0 - dx, from.range.1 - dx);
                    state.range = Some((x0, x1));
                }
                // Up and down: through the lanes (owner, 2026-10-25).
                state.scroll = (state.scroll - response.drag_delta().y).clamp(0.0, max_scroll);
            }
        }
    }
    if response.drag_stopped() {
        state.drag_cursor = None;
        state.drag_from = None;
    }
    // Right-click in the plot: the time cursors' menu, at that x.
    if response.secondary_clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        let mx = x0 + (p.x - plot.min.x).clamp(0.0, plot.width()) as f64 / w * (x1 - x0);
        state.menu_x = Some(mx);
        state.menu_snap = snap(mx, p, (x0, x1, state.scroll));
        // The event nearest to it in the lane under the pointer (else in any
        // lane): what a bookmark goes on. Any lane let a busy one (an event
        // every 0.5 s) win over the lane clicked (owner, 2026-11-20).
        let under = (plot.y_range().contains(p.y) && !data.lanes.is_empty())
            .then(|| lane_at(p.y, plot.min.y, lane_h, state.scroll, data.lanes.len()));
        let lanes: Vec<&Arc<Lane>> = match under {
            Some(k) => vec![&data.lanes[k]],
            None => data.lanes.iter().collect(),
        };
        state.menu_row = lanes
            .into_iter()
            .filter_map(|l| {
                let j = l.xs.partition_point(|&v| v < mx);
                let near = [j.checked_sub(1), (j < l.xs.len()).then_some(j)]
                    .into_iter()
                    .flatten()
                    .min_by(|&a, &b| (l.xs[a] - mx).abs().total_cmp(&(l.xs[b] - mx).abs()))?;
                Some(((l.xs[near] - mx).abs(), l.rows[near], l.name.clone()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, row, lane)| (row, lane));
        // A bookmark already on one of the lines: its name and note to edit.
        let rows = [state.menu_snap.as_ref().map(|s| s.2), state.menu_row.as_ref().map(|r| r.0)];
        let existing = rows.into_iter().flatten().find_map(|row| bookmarks.iter().find(|b| b.line == row));
        state.bookmark_note = existing.map(|b| b.note.clone()).unwrap_or_default();
        state.bookmark_name = existing.map(|b| b.name.clone()).unwrap_or_default();
    }
    let (menu_x, menu_row, menu_snap) = (state.menu_x, state.menu_row.clone(), state.menu_snap.clone());
    let mut bookmark = None;
    response.context_menu_with_fields(|ui| {
        let fields = (&mut state.bookmark_name, &mut state.bookmark_note);
        let snap = menu_snap.as_ref().map(|(x, lane, row)| (*x, lane.as_str(), *row));
        bookmark = cursor_menu(ui, &mut state.cursors, menu_x, snap, menu_row, fields);
    });
    out.bookmark = bookmark;
    if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.contains_pointer()) {
        let notches = ui.input_mut(|i| {
            i.smooth_scroll_delta = egui::Vec2::ZERO;
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                        egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => delta.y,
                        egui::MouseWheelUnit::Point => delta.y / 50.0,
                    }),
                    _ => None,
                })
                .sum::<f32>()
        });
        if notches != 0.0 && p.x < plot.min.x {
            state.scroll = (state.scroll - notches * lane_h / 2.0).clamp(0.0, max_scroll);
        } else if notches != 0.0 {
            let at = x0 + (p.x - plot.min.x).clamp(0.0, plot.width()) as f64 / w * (x1 - x0);
            let f = 0.8f64.powf(notches as f64);
            let zoomed = zoom_range((x0, x1), at, f, min_span((x0, x1), w));
            if zoomed != (x0, x1) {
                (x0, x1) = zoomed;
                state.range = Some(zoomed);
                // A drag goes on from the new view.
                if let Some(d) = &mut state.drag_from {
                    *d = DragFrom {
                        px: p.x,
                        range: zoomed,
                        cursor: state.drag_cursor.map_or(0.0, |i| state.cursors[i]),
                    };
                }
            }
        }
    }

    // ----- lanes -----
    let base = ui.painter_at(rect);
    let vis = ui.visuals();
    let text_color = vis.text_color();
    let weak = vis.weak_text_color();
    let grid = vis.widgets.noninteractive.bg_stroke.color;
    let panel_bg = vis.panel_fill;
    let font = FontId::monospace(11.0);
    let mut hovered_lane = None;
    // The lanes' own drawing stays above the axis (scrolled lanes are cut).
    let lanes_clip = Rect::from_min_max(pos2(rect.min.x, plot.min.y), pos2(rect.max.x, plot.max.y));
    let painter = base.with_clip_rect(lanes_clip);
    let mut drop_at = None;
    // Time cursors (dashed) and bookmarks: lines from the tags' strip to the
    // axis, drawn before the lanes, so a signal changing on the same x shows
    // over them (a marker there hid the change, red on a red signal worst).
    let amber = Color32::from_rgb(230, 150, 20);
    let red = Color32::from_rgb(220, 60, 60);
    let verticals: Vec<(f32, Color32, bool)> = (state.cursors.iter().map(|&c| (c, amber, true)))
        .chain(marks.iter().map(|m| (m.x, if m.annotation { crate::view::ANNOTATION_COLOR } else { red }, false)))
        .filter(|(x, ..)| (x0..=x1).contains(x))
        .map(|(x, c, dashed)| (to_px(x, x0, x1), c, dashed))
        .collect();
    let draw_verticals = |p: &egui::Painter, alpha: f32| {
        for &(px, c, dashed) in &verticals {
            let line = [pos2(px, strip.min.y), pos2(px, plot.max.y)];
            let stroke = Stroke::new(1.5, c.gamma_multiply(alpha));
            if dashed {
                p.extend(egui::Shape::dashed_line(&line, stroke, 5.0, 3.0));
            } else {
                p.line_segment(line, stroke);
            }
        }
    };
    draw_verticals(&base, 1.0);
    let mut band_areas = Vec::new();
    for (k, lane) in data.lanes.iter().enumerate() {
        let top = plot.min.y + k as f32 * lane_h - state.scroll;
        if top + lane_h < plot.min.y {
            continue;
        }
        if top > plot.max.y {
            break;
        }
        // Widgets only where they're in view.
        let shown = |r: Rect| r.min.y >= plot.min.y - 0.5 && r.max.y <= plot.max.y + 0.5;
        let area = Rect::from_min_max(pos2(plot.min.x, top + 3.0), pos2(plot.max.x, top + lane_h - 3.0));
        let next = state.colors.len();
        let color = crate::library::palette(*state.colors.entry(lane.name.clone()).or_insert(next));
        painter.line_segment([pos2(rect.min.x, top + lane_h), pos2(plot.max.x, top + lane_h)], Stroke::new(1.0, grid));
        // The lane's name, and a checkbox for its events, in the gutter.
        // Long names are shortened to fit beside the y labels (hover: all).
        let name = format!("@{}", lane.name);
        let fit = (((gutter - Y_LABELS_W - 8.0) / CHAR_W) as usize).max(4);
        let short = name_tail(&name, fit);
        painter.text(pos2(rect.min.x + 4.0, top + 4.0), Align2::LEFT_TOP, short, font.clone(), color);
        // Right-click the name: the y axis.
        let name_rect = Rect::from_min_size(pos2(rect.min.x, top), vec2(gutter - 4.0, 18.0));
        // Clipped to the lanes, so a lane scrolled half out of view doesn't
        // take the pointer from the rows above. Drag the name: move the lane.
        let name_r = ui.interact(
            name_rect.intersect(lanes_clip),
            ui.scope_id().with(("lane", &lane.name)),
            Sense::click_and_drag(),
        );
        if name_r.drag_started() {
            state.drag_lane = Some(k);
        }
        if name_r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if name_r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if name_r.drag_stopped()
            && let (Some(from), Some(p)) = (state.drag_lane.take(), ui.ctx().pointer_latest_pos())
        {
            let to = lane_at(p.y, plot.min.y, lane_h, state.scroll, data.lanes.len());
            if to != from {
                state.reorder = Some((from, to));
            }
        }
        let last = data.lanes.len() - 1;
        let (mut moved, mut removed) = (None, false);
        // A signal bound to a lifecycle of several keys has a lane per key:
        // removing one removes the signal, so every key's lane.
        let keys = data.lanes.iter().filter(|l| l.signal == lane.signal).count();
        let move_menu = |ui: &mut egui::Ui, moved: &mut Option<(usize, usize)>, removed: &mut bool| {
            ui.label(egui::RichText::new("Lane").strong());
            for (label, to, ok) in [
                ("↑ Move up", k.saturating_sub(1), k > 0),
                ("↓ Move down", k + 1, k < last),
                ("To the top", 0, k > 0),
                ("To the bottom", last, k < last),
            ] {
                if ui.add_enabled(ok, egui::Button::new(label)).clicked() {
                    *moved = Some((k, to));
                    ui.close();
                }
            }
            ui.separator();
            let label = match keys {
                1 => "✖ Remove from the plot".to_owned(),
                n => format!("✖ Remove @{} ({n} lanes)", lane.signal),
            };
            if ui
                .button(label)
                .on_hover_text("Take the signal out of this plot (tick it in 📈 Signals to plot it again)")
                .clicked()
            {
                *removed = true;
                ui.close();
            }
        };
        if lane.kind != SignalKind::Enum {
            let y = state.y.entry(lane.name.clone()).or_insert(YAxis::All);
            let markers = state.markers.entry(lane.name.clone()).or_default();
            name_r
                .on_hover_text(format!("{name}\nDrag: move the lane. Right-click: y axis, markers, order, remove"))
                .context_menu_with_fields(|ui| {
                    y_axis_menu(ui, y, lane.y_range);
                    ui.separator();
                    markers_menu(ui, markers, lane.y_range);
                    ui.separator();
                    move_menu(ui, &mut moved, &mut removed);
                });
        } else {
            name_r
                .on_hover_text(format!("{name}\nDrag: move the lane. Right-click: order, remove"))
                .context_menu(|ui| move_menu(ui, &mut moved, &mut removed));
        }
        if moved.is_some() {
            state.reorder = moved;
        }
        if removed {
            state.remove = Some(lane.signal.clone());
            ui.ctx().request_repaint();
        }
        let cb = Rect::from_min_size(pos2(rect.min.x + 4.0, top + 20.0), vec2(gutter - 10.0, 16.0));
        let mut show = state.events.contains(&lane.name);
        if shown(cb)
            && ui
                .put(cb, egui::Checkbox::new(&mut show, egui::RichText::new("events").small()))
                .on_hover_text("Mark the events: the lines where the value was received")
                .changed()
        {
            if show {
                state.events.insert(lane.name.clone());
            } else {
                state.events.remove(&lane.name);
            }
        }
        if response.hover_pos().is_some_and(|p| p.y >= top.max(plot.min.y) && p.y < top + lane_h) {
            hovered_lane = Some((k, area));
        }
        if lane.xs.is_empty() {
            painter.text(area.left_center(), Align2::LEFT_CENTER, "  no events", font.clone(), weak);
            continue;
        }
        let (i0, i1) = (lane.xs.partition_point(|&x| x < x0), lane.xs.partition_point(|&x| x <= x1));
        // The state at the left edge is the last event before it.
        let from = i0.saturating_sub(1);
        match lane.kind {
            SignalKind::Enum => {
                let ink = (weak, panel_bg, text_color);
                draw_bands(&painter, lane, area, from, i1, |x| to_px(x, x0, x1), &font, ink);
                band_areas.push(area.intersect(lanes_clip));
            }
            _ => {
                let markers = state.markers.get(&lane.name).map_or(&[][..], Vec::as_slice);
                let (lo, hi) = match state.y.get(&lane.name).copied().unwrap_or(YAxis::All) {
                    YAxis::All => with_markers(lane.y_range, markers),
                    YAxis::Visible => with_markers(lane.min_max(from, i1.max(from + 1)), markers),
                    YAxis::Fixed(lo, hi) => (lo, hi),
                };
                // Labels show the range; a little room around the values.
                let (lo_l, hi_l) = (lo, hi);
                let pad = if hi > lo { (hi - lo) * 0.08 } else { 1.0 };
                let (lo, hi) = (lo - pad, hi + pad);
                let to_py =
                    |y: f64| (area.max.y - ((y - lo) / (hi - lo)) as f32 * area.height()).clamp(area.min.y, area.max.y);
                draw_steps(&painter, lane, area, from..i1, |x| to_px(x, x0, x1), to_py, color);
                // Markers: dashed lines, the label and value at the right.
                for m in markers.iter().filter(|m| (lo..=hi).contains(&m.value)) {
                    let y = to_py(m.value);
                    let stroke = Stroke::new(1.0, text_color.gamma_multiply(0.7));
                    painter.extend(egui::Shape::dashed_line(
                        &[pos2(area.min.x, y), pos2(area.max.x, y)],
                        stroke,
                        6.0,
                        4.0,
                    ));
                    let text = if m.label.is_empty() {
                        short_num(m.value)
                    } else {
                        format!("{} {}", m.label, short_num(m.value))
                    };
                    painter.text(pos2(area.max.x - 4.0, y - 1.0), Align2::RIGHT_BOTTOM, text, font.clone(), text_color);
                }
                let fmt = |v: f64| short_num(v);
                painter.text(pos2(plot.min.x - 4.0, area.min.y), Align2::RIGHT_TOP, fmt(hi_l), font.clone(), weak);
                painter.text(pos2(plot.min.x - 4.0, area.max.y), Align2::RIGHT_BOTTOM, fmt(lo_l), font.clone(), weak);
            }
        }
        if show {
            draw_ticks(&painter, lane, area, i0, i1, |x| to_px(x, x0, x1), color);
        }
    }
    // Where a dragged lane would go: a line between lanes.
    if let (Some(from), Some(p)) = (state.drag_lane, ui.ctx().pointer_latest_pos()) {
        let to = lane_at(p.y, plot.min.y, lane_h, state.scroll, data.lanes.len());
        drop_at =
            (to != from).then(|| plot.min.y + (if to > from { to + 1 } else { to }) as f32 * lane_h - state.scroll);
    }
    if let Some(y) = drop_at {
        painter.line_segment([pos2(rect.min.x, y), pos2(plot.max.x, y)], Stroke::new(2.5, text_color));
    }

    // Axis, cursors and tags: not clipped to the lanes.
    let painter = base;
    if let Some(thumb) = thumb.filter(|_| !capturing) {
        painter.rect_filled(bar, 3.0, grid.gamma_multiply(0.4));
        let c = if state.drag_scroll { text_color } else { weak };
        painter.rect_filled(thumb, 3.0, c.gamma_multiply(0.8));
    }

    // ----- axis -----
    let axis_y = plot.max.y;
    painter.line_segment([pos2(plot.min.x, axis_y), pos2(plot.max.x, axis_y)], Stroke::new(1.0, grid));
    let step = nice_step((x1 - x0) / (w / 110.0).max(1.0), data.is_time);
    // Round in the time shown (local time's hours and days).
    let shift = if data.is_time { nerka_core::time::shown(x0) - x0 } else { 0.0 };
    let mut t = ((x0 + shift) / step).ceil() * step - shift;
    while t <= x1 {
        let px = to_px(t, x0, x1);
        painter.line_segment([pos2(px, plot.min.y), pos2(px, axis_y)], Stroke::new(1.0, grid.gamma_multiply(0.5)));
        painter.text(pos2(px, axis_y + 2.0), Align2::CENTER_TOP, x_label(t, step, data.is_time), font.clone(), weak);
        t += step;
    }

    // ----- time cursors and bookmarks: lines through the lanes; their tags
    // and the Δt between neighbours in a strip of their own above the lanes
    // (owner, 2026-10-25: not over the values); the lines are drawn under
    // the lanes, above -----
    // Over enum bands, which hide them: faint, so a change stays visible.
    for area in &band_areas {
        draw_verticals(&painter.with_clip_rect(*area), 0.45);
    }
    let placed = placed_of(&state.cursors, &marks);
    // Tags, left to right, in rows: one that would hide the name of the one
    // before it goes a row down (owner, 2026-11-02: two bookmarks on one x
    // are two). Each is cut where the next one in its row starts (hover:
    // all of it).
    let tags = tags_in_view(&state.cursors, &marks, (x0, x1), |x| to_px(x, x0, x1));
    let mut rows = tag_rows_of(ui, &tags, MAX_TAG_ROWS);
    if tagged > 0 && rows.iter().max().map_or(1, |r| r + 1) != tag_rows {
        // The strip has another height from the next frame on.
        ui.ctx().request_repaint();
        rows.iter_mut().for_each(|r| *r = (*r).min(tag_rows.max(1) - 1));
    }
    for (k, (px, tag)) in tags.iter().enumerate() {
        let row = rows[k];
        let next = (k + 1..tags.len()).find(|&j| rows[j] == row).map_or(rect.max.x, |j| tags[j].0);
        let (text, fill, ink) = match tag {
            Tag::Cursor(i) => (cursor_name(*i), amber, Color32::BLACK),
            Tag::Mark(m) => {
                let fill = if m.annotation { crate::view::ANNOTATION_COLOR } else { red };
                (format!("{} {}", m.name(), m.note).trim_end().to_owned(), fill, Color32::WHITE)
            }
        };
        let galley = painter.layout_no_wrap(text, font.clone(), ink);
        let w = (galley.size().x + 4.0).min((next - px - 1.0).max(14.0));
        let top = strip.min.y + row as f32 * MARK_ROW;
        let r = Rect::from_min_size(pos2(px - 1.0, top), vec2(w, MARK_ROW - 2.0));
        let clip = painter.with_clip_rect(r.intersect(rect));
        clip.rect_filled(r, 2.0, fill);
        clip.galley(pos2(r.min.x + 2.0, r.center().y - galley.size().y / 2.0), galley, ink);
        if let Tag::Mark(m) = tag {
            let resp = ui.interact(r, ui.scope_id().with(("bookmark", m.line)), Sense::click());
            let tip = if m.note.is_empty() {
                format!("{}, line {}", m.name, m.line + 1)
            } else {
                format!("{}, line {}: {}", m.name, m.line + 1, m.note)
            };
            if resp.on_hover_text(format!("{tip}\nClick: go to the line")).clicked() {
                out.goto = Some(m.line);
            }
        }
    }
    // Δt between neighbours on the row below the tags; a label too long
    // for its span goes on a row of its own below, centred on the span with
    // a tick up to it (owner, 2026-12-02: close cursors' and bookmarks' Δt
    // were cut to nothing). One with no row left shows on hover.
    let dt_y = strip.min.y + tag_rows as f32 * MARK_ROW + MARK_ROW / 2.0;
    let labels = dt_labels(ui, &placed, (x0, x1), |x| to_px(x, x0, x1), (plot.min.x, plot.max.x), data.is_time);
    if labels.iter().filter_map(|l| l.row).max().map_or(1, |r| r + 1) != dt_rows.max(1) && tagged > 1 {
        // The strip has another height from the next frame on.
        ui.ctx().request_repaint();
    }
    for (k, l) in labels.iter().enumerate() {
        let (pa, pb) = (l.pa, l.pb);
        let stroke = Stroke::new(1.0, amber);
        painter.line_segment([pos2(pa, dt_y), pos2(pb, dt_y)], stroke);
        painter.line_segment([pos2(pa, dt_y - 4.0), pos2(pa, dt_y + 4.0)], stroke);
        painter.line_segment([pos2(pb, dt_y - 4.0), pos2(pb, dt_y + 4.0)], stroke);
        let span = Rect::from_min_max(pos2(pa, dt_y - 8.0), pos2(pb, dt_y + 8.0));
        let galley = painter.layout_no_wrap(l.text.clone(), font.clone(), amber);
        match l.row {
            Some(0) => {
                let at = pos2(((pa + pb) / 2.0 - galley.size().x / 2.0).max(pa + 3.0), dt_y - galley.size().y / 2.0);
                let clip = painter.with_clip_rect(span.shrink2(vec2(3.0, 0.0)).intersect(rect));
                clip.rect_filled(Rect::from_min_size(at, galley.size()).expand(1.0), 2.0, ui.visuals().panel_fill);
                clip.galley(at, galley, amber);
            }
            Some(r) if r < dt_rows => {
                let c = (pa + pb) / 2.0;
                let y = dt_y + r as f32 * MARK_ROW;
                painter.line_segment([pos2(c, dt_y + 4.0), pos2(c, y - galley.size().y / 2.0)], stroke);
                let at = pos2(
                    (c - galley.size().x / 2.0).clamp(strip.min.x, (strip.max.x - galley.size().x).max(strip.min.x)),
                    y - galley.size().y / 2.0,
                );
                let clip = painter.with_clip_rect(strip.intersect(rect));
                clip.rect_filled(Rect::from_min_size(at, galley.size()).expand(1.0), 2.0, ui.visuals().panel_fill);
                clip.galley(at, galley, amber);
            }
            _ => {}
        }
        ui.interact(span, ui.scope_id().with(("dt", k)), Sense::hover()).on_hover_text(&l.text);
    }

    // ----- lifecycles: a line where each starts (red after one that ended
    // badly), labelled at the top of the lanes (owner, 2026-11-06); only
    // those plotted (owner, 2026-11-07). Each plotted lifecycle has a row of
    // labels and a dash of its own, so ECUs that boot together are all
    // named (owner, 2026-11-09: U1); a label that would run into the one
    // before in its row is left out, and the hover names every start. -----
    // At most a line per pixel column (red if one there follows a bad
    // end), and only the labels that fit are laid out: a trace can have
    // tens of thousands of lifecycles (all of them drawn made a mesh past
    // the GPU's buffer limit, and nerka crashed).
    let label_font = FontId::monospace(9.0);
    let label_rows = data.lives.len().min(LIFE_ROWS).min(((axis_y - plot.min.y) / LIFE_ROW) as usize).max(1);
    let char_w = painter.layout_no_wrap("0".into(), label_font.clone(), weak).size().x;
    let mut rows = LabelRows::new(label_rows);
    let hover_x = response.hover_pos().filter(|p| plot.contains(*p)).map(|p| p.x);
    let (mut near, mut more) = (Vec::new(), 0usize);
    for (k, m) in data.lives.iter().enumerate() {
        let dash = 2.0 + 2.0 * (k % LIFE_ROWS) as f32;
        let line = |px: f32, bad: bool| {
            let c = if bad { red } else { weak };
            let line = [pos2(px, plot.min.y), pos2(px, axis_y)];
            painter.extend(egui::Shape::dashed_line(&line, Stroke::new(1.0, c), dash, 2.0));
        };
        // A run of columns with starts at most 3 pixels apart: (pixel, the
        // first start's x, bad). Three or more are one shaded band (red if
        // one follows a bad end), not a line each.
        let band = |cols: &mut Vec<(f32, f32, bool)>| {
            if cols.len() >= 3 {
                let c = if cols.iter().any(|c| c.2) { red } else { weak };
                let r = Rect::from_min_max(pos2(cols[0].1, plot.min.y), pos2(cols[cols.len() - 1].1 + 1.0, axis_y));
                painter.rect_filled(r, 0.0, c.gamma_multiply(0.25));
            } else {
                for &(_, at, bad) in cols.iter() {
                    line(at, bad);
                }
            }
            cols.clear();
        };
        let (i0, i1) = (m.xs.partition_point(|&x| x < x0), m.xs.partition_point(|&x| x <= x1));
        let mut cols: Vec<(f32, f32, bool)> = Vec::new();
        for i in i0..i1 {
            let px = to_px(m.xs[i], x0, x1);
            let c = px.floor();
            match cols.last_mut() {
                Some(last) if last.0 == c => last.2 |= m.bad[i],
                Some(last) if c - last.0 <= 3.0 => cols.push((c, px, m.bad[i])),
                _ => {
                    band(&mut cols);
                    cols.push((c, px, m.bad[i]));
                }
            }
            let label = || format!("{} #{}", m.name, m.numbers[i]);
            let w = (m.name.chars().count() + 2 + m.numbers[i].to_string().len()) as f32 * char_w;
            if let Some(row) = rows.place(k, px, w) {
                let c = if m.bad[i] { red } else { weak };
                let at = pos2(px + 2.0, plot.min.y + 1.0 + row as f32 * LIFE_ROW);
                painter.text(at, Align2::LEFT_TOP, label(), label_font.clone(), c);
            }
            if hover_x.is_some_and(|h| (px - h).abs() <= 3.0) {
                if near.len() < 10 {
                    near.push(format!("{} starts on line {}", label(), m.rows[i] + 1));
                } else {
                    more += 1;
                }
            }
        }
        band(&mut cols);
    }
    if more > 0 {
        near.push(format!("… and {more} more"));
    }
    let life_tip = (!near.is_empty()).then(|| near.join("\n"));

    // ----- cursor -----
    if let Some(cx) = clock.at(file, clock_series.as_ref(), cursor).filter(|x| (x0..=x1).contains(x)) {
        let px = to_px(cx, x0, x1);
        painter.line_segment([pos2(px, plot.min.y), pos2(px, axis_y)], Stroke::new(1.5, text_color));
    }

    // ----- hover and click: the lane's value at the pointer -----
    let lane_at = response.hover_pos().filter(|p| plot.contains(*p)).zip(hovered_lane);
    if lane_at.is_none()
        && let Some(tip) = life_tip
    {
        response.on_hover_text_at_pointer(tip);
    } else if let Some((p, (k, _))) = lane_at {
        let lane = &data.lanes[k];
        let x = x0 + (p.x - plot.min.x) as f64 / w * (x1 - x0);
        let at = lane.xs.partition_point(|&v| v <= x).checked_sub(1);
        let mut tip = format!("{}  ", if data.is_time { format_time(x, 6) } else { format!("line {}", x as u64 + 1) });
        // Why the state starts again at an assumed point.
        let why = |i: usize| {
            if lane.file_starts.contains(&lane.rows[i]) {
                format!("no event yet in the file (from line {})", lane.rows[i] + 1)
            } else {
                format!("a lifecycle started on line {}", lane.rows[i] + 1)
            }
        };
        match at {
            Some(i) if !lane.ys[i].is_finite() => {
                tip.push_str(&format!("@{}: unset ({})", lane.name, why(i)));
            }
            Some(i) => {
                let v = match lane.kind {
                    SignalKind::Enum => lane.labels.get(lane.ys[i] as usize).cloned().unwrap_or_default(),
                    _ => lane.ys[i].to_string(),
                };
                if lane.assumed[i] {
                    tip.push_str(&format!("@{} = {v}  (default: {})", lane.name, why(i)));
                } else {
                    tip.push_str(&format!("@{} = {v}  (event on line {})", lane.name, lane.rows[i] + 1));
                }
            }
            None => tip.push_str(&format!("@{}: no event yet", lane.name)),
        }
        // States too short to see at this zoom near the pointer: named.
        if lane.kind == SignalKind::Enum {
            let tol = SHORT_BAND as f64 * (x1 - x0) / w;
            if let Some(near) = hidden_states(lane, x - tol, x + tol) {
                tip.push('\n');
                tip.push_str(&near.text(data.is_time));
            }
        }
        if let Some(life) = life_tip {
            tip.push('\n');
            tip.push_str(&life);
        }
        let clicked = response.clicked();
        response.on_hover_text_at_pointer(tip);
        if clicked {
            // The nearest event in the lane.
            let j = lane.xs.partition_point(|&v| v < x);
            let near = [j.checked_sub(1), (j < lane.xs.len()).then_some(j)]
                .into_iter()
                .flatten()
                .min_by(|&a, &b| (lane.xs[a] - x).abs().total_cmp(&(lane.xs[b] - x).abs()));
            out.goto = near.map(|i| lane.rows[i]);
        }
    }
    out
}

/// The kept plots: a list to switch to one, and ⋮ to keep this one by a
/// name, make a new empty one, save or delete (like presets).
fn plots_list(ui: &mut egui::Ui, state: &mut PlotState, saved: &[SavedPlot]) -> Option<PlotAction> {
    let mut action = None;
    let cur = state.name.as_deref().and_then(|n| saved.iter().find(|p| p.name == n));
    let label = |p: &SavedPlot| {
        let mut l = p.name.clone();
        if p.changed {
            l.push_str(" *");
        }
        if p.session {
            l.push_str(" •");
        }
        l
    };
    let selected = cur.map_or("(unnamed)".to_owned(), label);
    egui::ComboBox::from_id_salt("kept-plots").width(130.0).selected_text(selected).show_ui(ui, |ui| {
        if saved.is_empty() {
            ui.weak("No kept plots yet: ⋮ → Keep this plot as…");
        }
        for p in saved {
            let tip = if p.session { "Switch to it\nKept for this session only (•)" } else { "Switch to it" };
            if ui.selectable_label(cur.is_some_and(|c| c.name == p.name), label(p)).on_hover_text(tip).clicked() {
                action = Some(PlotAction::Use(p.name.clone()));
            }
        }
    });
    ui.menu_button("⋮", |ui| {
        if ui.button("New plot").on_hover_text("A blank plot, without a name (a kept one stays kept)").clicked() {
            action = Some(PlotAction::Blank);
            ui.close();
        }
        let tip = "Its lanes, y axes, markers and events, by a name: Keep (this session) or Save (to disk)";
        if ui.button("Keep this plot as…").on_hover_text(tip).clicked() {
            state.naming = Some(String::new());
            ui.close();
        }
        if let Some(c) = cur {
            let name = c.name.clone();
            let (text, tip) = if c.session {
                (format!("Save '{name}' to disk"), "To the plots folder, for later sessions")
            } else {
                (format!("Save '{name}'"), "Overwrites its file")
            };
            // A kept plot changes only here (owner, 2026-11-09: U5); until
            // then the changes are this tab's draft, marked `*`.
            if c.session
                && ui
                    .add_enabled(c.changed, egui::Button::new(format!("Keep changes to '{name}'")))
                    .on_hover_text("For this session only")
                    .clicked()
            {
                action = Some(PlotAction::Update);
                ui.close();
            }
            if ui.add_enabled(c.changed || c.session, egui::Button::new(text)).on_hover_text(tip).clicked() {
                action = Some(PlotAction::Save);
                ui.close();
            }
            if ui
                .add_enabled(c.changed, egui::Button::new(format!("Revert '{name}'")))
                .on_hover_text("Drop this tab's changes: back to the plot as kept")
                .clicked()
            {
                action = Some(PlotAction::Revert);
                ui.close();
            }
            let sure = state.confirm_delete.as_deref() == Some(&name);
            let del = if sure { format!("Really delete '{name}'?") } else { format!("Delete '{name}'…") };
            if ui.button(del).clicked() {
                if sure {
                    action = Some(PlotAction::Delete(name));
                    state.confirm_delete = None;
                    ui.close();
                } else {
                    state.confirm_delete = Some(name);
                }
            }
        }
    })
    .response
    .on_hover_text("New plot, keep, save or delete plots");
    action
}

/// The row where a name is typed to keep this plot by (⋮ → Keep…).
fn naming_row(ui: &mut egui::Ui, state: &mut PlotState, saved: &[SavedPlot]) -> Option<PlotAction> {
    let name = state.naming.as_mut()?;
    let (mut action, mut close) = (None, false);
    ui.horizontal(|ui| {
        ui.label("Keep this plot as:");
        let r = ui.add(egui::TextEdit::singleline(name).hint_text("plot name").desired_width(120.0));
        r.request_focus();
        let n = name.trim().to_owned();
        let problem = if n.is_empty() {
            Some("Type a name")
        } else if !nerka_core::preset::valid_name(&n) {
            Some("No . \" # : / \\ * ? < > | and no spaces at the ends")
        } else if saved.iter().any(|p| p.name == n) {
            Some("A plot with this name is kept: pick it and save")
        } else {
            None
        };
        let ok = problem.is_none();
        let keep = ui.add_enabled(ok, egui::Button::new("Keep")).on_hover_text("For this session only");
        let save = ui.add_enabled(ok, egui::Button::new("Save")).on_hover_text("To disk");
        let enter = ok && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if keep.clicked() || enter {
            action = Some(PlotAction::Keep { name: n.clone(), store: false });
            close = true;
        }
        if save.clicked() {
            action = Some(PlotAction::Keep { name: n.clone(), store: true });
            close = true;
        }
        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(p) = problem
            && !n.is_empty()
        {
            ui.colored_label(ui.visuals().error_fg_color, p);
        }
    });
    if close {
        state.naming = None;
    }
    action
}

/// `name` cut to `fit` characters, keeping its end (owner, 2026-10-28:
/// names differ at the end, `nav_speed_front` / `nav_speed_rear`).
pub(crate) fn name_tail(name: &str, fit: usize) -> String {
    let n = name.chars().count();
    if n <= fit {
        return name.to_owned();
    }
    let (i, _) = name.char_indices().nth(n - (fit - 1)).expect("n > fit");
    format!("…{}", &name[i..])
}

/// A time cursor's name: A … Z, then C27 and so on.
fn cursor_name(i: usize) -> String {
    match u8::try_from(i).ok().filter(|&i| i < 26) {
        Some(i) => char::from(b'A' + i).to_string(),
        None => format!("C{}", i + 1),
    }
}

/// A time difference: µs, ms, s, or h m s; a number of lines without time.
fn duration(dt: f64, is_time: bool) -> String {
    if !is_time {
        let n = dt.round() as i64;
        return format!("{n} line{}", if n.abs() == 1 { "" } else { "s" });
    }
    let a = dt.abs();
    let sign = if dt < 0.0 { "-" } else { "" };
    if a < 1e-3 {
        format!("{sign}{:.1} µs", a * 1e6)
    } else if a < 1.0 {
        format!("{sign}{:.3} ms", a * 1e3)
    } else if a < 3600.0 {
        format!("{sign}{a:.3} s")
    } else {
        let s = a.rem_euclid(60.0);
        let m = (a / 60.0).floor() as u64;
        format!("{sign}{}h {}m {s:.3}s", m / 60, m % 60)
    }
}

/// The header line: each cursor's place, and Δt between neighbours.
fn cursor_summary(cursors: &[f64], marks: &[BookmarkCursor], is_time: bool) -> String {
    let at = |x: f64| if is_time { format_time(x, 6) } else { format!("line {}", x.round() as i64 + 1) };
    let mut parts: Vec<String> =
        cursors.iter().enumerate().map(|(i, &c)| format!("{} {}", cursor_name(i), at(c))).collect();
    parts.extend(marks.iter().map(|m| format!("{} {}", m.name(), at(m.x))));
    let mut placed: Vec<(String, f64)> = cursors.iter().enumerate().map(|(i, &c)| (cursor_name(i), c)).collect();
    placed.extend(marks.iter().map(|m| (m.name(), m.x)));
    placed.sort_by(|a, b| a.1.total_cmp(&b.1));
    for pair in placed.windows(2) {
        parts.push(format!("Δ {}→{} {}", pair[0].0, pair[1].0, duration(pair[1].1 - pair[0].1, is_time)));
    }
    parts.join("   ")
}

/// A picture of the plot with all its lanes: the lanes are scrolled
/// through, a picture taken at each place, and the parts put together.
#[derive(Default)]
struct Capture {
    /// Where the lanes were scrolled before.
    back_to: f32,
    parts: Vec<ColorImage>,
    scrolls: Vec<f32>,
    /// The part being taken (filled outside the frame).
    pending: Arc<Mutex<Option<ColorImage>>>,
    waiting: bool,
    /// Frames to let pass after scrolling, before taking a part.
    settle: u8,
}

/// The lane at height `y` (for a dropped lane), within `0..n`.
fn lane_at(y: f32, top: f32, lane_h: f32, scroll: f32, n: usize) -> usize {
    (((y - top + scroll) / lane_h).floor().max(0.0) as usize).min(n.saturating_sub(1))
}

/// Move lane `from` to place `to` (`lanes`: the lanes' names in order) in
/// `plotted`, which may also hold signals without a lane (not built yet).
fn move_lane(plotted: &mut Vec<String>, lanes: &[String], from: usize, to: usize) {
    let (Some(name), Some(target)) = (lanes.get(from), lanes.get(to)) else { return };
    let Some(i) = plotted.iter().position(|n| n == name) else { return };
    let moving = plotted.remove(i);
    let Some(j) = plotted.iter().position(|n| n == target) else {
        plotted.insert(i, moving);
        return;
    };
    // Down: after the target; up: before it.
    plotted.insert(if to > from { j + 1 } else { j }, moving);
}

/// A bookmark drawn as a cursor.
struct BookmarkCursor {
    line: LineNo,
    name: String,
    note: String,
    x: f64,
    /// An agent's annotation: 🤖 and violet instead of 🔖 and red.
    annotation: bool,
}

impl BookmarkCursor {
    /// Its name in Δt and the summary: 🔖 (an annotation: 🤖) and the
    /// bookmark's name.
    fn name(&self) -> String {
        let glyph = if self.annotation { crate::view::ANNOTATION_GLYPH } else { "🔖" };
        format!("{glyph}{}", self.name)
    }
}

/// A tag in the strip above the lanes.
enum Tag<'m> {
    Cursor(usize),
    Mark(&'m BookmarkCursor),
}

/// The time cursors' and bookmarks' tags in `x0..=x1`, left to right, with
/// where each starts (`to_px`).
fn tags_in_view<'m>(
    cursors: &[f64],
    marks: &'m [BookmarkCursor],
    (x0, x1): (f64, f64),
    to_px: impl Fn(f64) -> f32,
) -> Vec<(f32, Tag<'m>)> {
    let mut tags: Vec<(f32, Tag)> = cursors
        .iter()
        .enumerate()
        .filter(|(_, c)| (x0..=x1).contains(*c))
        .map(|(i, &c)| (to_px(c), Tag::Cursor(i)))
        .collect();
    tags.extend(marks.iter().filter(|m| (x0..=x1).contains(&m.x)).map(|m| (to_px(m.x), Tag::Mark(m))));
    tags.sort_by(|a, b| a.0.total_cmp(&b.0));
    tags
}

/// The row of each tag (`stack_tags`): what must show of one is its name.
fn tag_rows_of(ui: &egui::Ui, tags: &[(f32, Tag)], rows: usize) -> Vec<usize> {
    let font = FontId::monospace(11.0);
    let spans: Vec<(f32, f32)> = tags
        .iter()
        .map(|(px, tag)| {
            let name = match tag {
                Tag::Cursor(i) => cursor_name(*i),
                Tag::Mark(m) => m.name(),
            };
            (*px, ui.painter().layout_no_wrap(name, font.clone(), Color32::WHITE).size().x + 4.0)
        })
        .collect();
    stack_tags(&spans, rows)
}

/// Rows for tags at `px` (left to right) that need `w` to show: each goes in
/// the first row free from its x on, so none hides the one before it; at
/// most `rows` rows (at least one), and with none free, the row that frees
/// first.
fn stack_tags(spans: &[(f32, f32)], rows: usize) -> Vec<usize> {
    let mut ends: Vec<f32> = Vec::new();
    spans
        .iter()
        .map(|&(px, w)| {
            let row = match ends.iter().position(|&end| px >= end) {
                Some(r) => r,
                None if ends.len() < rows.max(1) => {
                    ends.push(px);
                    ends.len() - 1
                }
                None => (0..ends.len()).min_by(|&a, &b| ends[a].total_cmp(&ends[b])).unwrap_or(0),
            };
            ends[row] = px + w + 1.0;
            row
        })
        .collect()
}

/// The cursors' and bookmarks' places, by x: what the Δt are between.
fn placed_of(cursors: &[f64], marks: &[BookmarkCursor]) -> Vec<(String, f64)> {
    let mut placed: Vec<(String, f64)> = cursors.iter().enumerate().map(|(i, &c)| (cursor_name(i), c)).collect();
    placed.extend(marks.iter().map(|m| (m.name(), m.x)));
    placed.sort_by(|a, b| a.1.total_cmp(&b.1));
    placed
}

/// Rows below the Δt row for labels too long for their span.
const DT_SPILL_ROWS: usize = 2;

/// A Δt between neighbours: its span in pixels, its text and the row of
/// its label (0: in its span; 1…: a row below; `None`: no room, on hover).
struct DtLabel {
    pa: f32,
    pb: f32,
    text: String,
    row: Option<usize>,
}

/// The Δt between neighbouring `placed` ones in view `x0..x1`, their
/// spans clamped to `bounds`.
fn dt_labels(
    ui: &egui::Ui,
    placed: &[(String, f64)],
    (x0, x1): (f64, f64),
    to_px: impl Fn(f64) -> f32,
    bounds: (f32, f32),
    is_time: bool,
) -> Vec<DtLabel> {
    let font = FontId::monospace(11.0);
    let mut out: Vec<(DtLabel, f32)> = Vec::new();
    for pair in placed.windows(2) {
        let ((ni, a), (nj, b)) = ((&pair[0].0, pair[0].1), (&pair[1].0, pair[1].1));
        let (pa, pb) = (to_px(a).max(bounds.0), to_px(b).min(bounds.1));
        if pb <= pa {
            continue;
        }
        // Just the time: the ends' names are on their tags; an end out of
        // view is named (owner, 2026-10-25).
        let dt = duration(b - a, is_time);
        let text = match (a < x0, b > x1) {
            (false, false) => dt,
            (true, false) => format!("‹ {ni}  {dt}"),
            (false, true) => format!("{dt}  {nj} ›"),
            (true, true) => format!("‹ {ni}  {dt}  {nj} ›"),
        };
        let w = ui.painter().layout_no_wrap(text.clone(), font.clone(), Color32::WHITE).size().x;
        out.push((DtLabel { pa, pb, text, row: None }, w));
    }
    let rows = dt_rows(&out.iter().map(|(l, w)| (l.pa, l.pb, *w)).collect::<Vec<_>>(), DT_SPILL_ROWS);
    out.into_iter().zip(rows).map(|((l, _), row)| DtLabel { row, ..l }).collect()
}

/// The row of each Δt label `(span from, span to, width)`, left to right: 0
/// when it fits in its span; else the first of `spill` rows below where,
/// centred on its span, it runs into no label before it; `None` without.
fn dt_rows(labels: &[(f32, f32, f32)], spill: usize) -> Vec<Option<usize>> {
    let mut ends = vec![f32::MIN; spill];
    labels
        .iter()
        .map(|&(pa, pb, w)| {
            if w + 6.0 <= pb - pa {
                return Some(0);
            }
            let c = (pa + pb) / 2.0;
            let (from, to) = (c - w / 2.0 - 3.0, c + w / 2.0 + 3.0);
            let r = ends.iter().position(|&end| from >= end)?;
            ends[r] = to;
            Some(r + 1)
        })
        .collect()
}

/// Rows of lifecycle labels at most, and the height of one.
const LIFE_ROWS: usize = 4;
const LIFE_ROW: f32 = 11.0;

/// The row of each lifecycle label `(lifecycle, px, width)`, or `None` where
/// it would run into the label before it in that row: lifecycle `k` has row
/// `k` (the last of `rows` shared by the rest), so two lifecycles starting
/// at one x are both labelled (U1).
#[cfg(test)]
fn life_label_rows(spans: &[(usize, f32, f32)], rows: usize) -> Vec<Option<usize>> {
    let mut r = LabelRows::new(rows);
    spans.iter().map(|&(k, px, w)| r.place(k, px, w)).collect()
}

/// The rows of lifecycle labels as they are placed, left to right per
/// lifecycle: a row per lifecycle (the last shared), a label left out where
/// it would run into the one before it in its row.
struct LabelRows {
    ends: Vec<f32>,
}

impl LabelRows {
    fn new(rows: usize) -> LabelRows {
        LabelRows { ends: vec![f32::NEG_INFINITY; rows.max(1)] }
    }

    /// The row for lifecycle `k`'s label at `px`, `w` wide, if it fits.
    fn place(&mut self, k: usize, px: f32, w: f32) -> Option<usize> {
        let row = k.min(self.ends.len() - 1);
        (px > self.ends[row] + 4.0).then(|| {
            self.ends[row] = px + 2.0 + w;
            row
        })
    }
}

/// What the plot is waiting for, with a spinner: the window is alive
/// (owner, 2026-11-15: on a big file it said "Collecting events…" for a
/// while, still).
fn busy(ui: &mut egui::Ui, what: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(12.0));
        ui.weak(what);
    });
}

/// A right-click menu with fields in it (a note, marker labels and values).
/// A plain context menu closes on any click, inside it too, so its fields
/// couldn't be typed in; this one closes on a click outside, Esc or its own
/// buttons.
trait FieldMenu {
    fn context_menu_with_fields(&self, add: impl FnOnce(&mut egui::Ui));
}

impl FieldMenu for egui::Response {
    fn context_menu_with_fields(&self, add: impl FnOnce(&mut egui::Ui)) {
        egui::Popup::context_menu(self).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(add);
    }
}

/// The plot's right-click menu: time cursors (`x`: where it was opened),
/// and a bookmark (with `note`) on `row`, the nearest event's line (in
/// that lane). Returns the bookmark to set.
fn cursor_menu(
    ui: &mut egui::Ui,
    cursors: &mut Vec<f64>,
    x: Option<f64>,
    snapped: Option<(f64, &str, LineNo)>,
    row: Option<(LineNo, String)>,
    (name, note): (&mut String, &mut String),
) -> Option<(LineNo, String, String)> {
    let mut bookmark = None;
    if row.is_some() || snapped.is_some() {
        ui.label(egui::RichText::new("Bookmark").strong());
        // The name is what the plot's tag and the Bookmarks panel show
        // first; the note says more (hover).
        egui::Grid::new("bookmark-fields").num_columns(2).show(ui, |ui| {
            ui.label("name");
            ui.add(egui::TextEdit::singleline(name).hint_text("B1, B2… if empty").desired_width(160.0));
            ui.end_row();
            ui.label("note");
            ui.add(egui::TextEdit::singleline(note).hint_text("optional").desired_width(160.0));
            ui.end_row();
        });
        // The change near the click first: exactly where a value changed.
        if let Some((_, lane, line)) = snapped {
            let r = ui.button(format!("🔖 Bookmark the change of @{lane} (line {})", line + 1));
            if r.on_hover_text("The line where its value changes, near where you clicked").clicked() {
                bookmark = Some((line, name.trim().to_owned(), note.trim().to_owned()));
                ui.close();
            }
        }
        if let Some((line, lane)) = row.filter(|(line, _)| snapped.is_none_or(|s| s.2 != *line)) {
            let r = ui.button(format!("🔖 Bookmark line {}", line + 1));
            if r.on_hover_text(format!("The event of @{lane} nearest to where you clicked")).clicked() {
                bookmark = Some((line, name.trim().to_owned(), note.trim().to_owned()));
                ui.close();
            }
        }
        ui.separator();
    }
    ui.label(egui::RichText::new("Time cursors").strong());
    let Some(x) = x else { return bookmark };
    let name = cursor_name(cursors.len());
    if ui.button(format!("Place cursor {name} here")).clicked() {
        cursors.push(x);
        ui.close();
    }
    if let Some((at, lane, _)) = snapped {
        let tip = "Where the value of the signal nearest to the click changes (the lane under the pointer first)";
        if ui.button(format!("Place cursor {name} at the change of @{lane}")).on_hover_text(tip).clicked() {
            cursors.push(at);
            ui.close();
        }
    }
    let near = (0..cursors.len()).min_by(|&a, &b| (cursors[a] - x).abs().total_cmp(&(cursors[b] - x).abs()));
    if let Some(i) = near
        && ui.button(format!("Remove cursor {}", cursor_name(i))).clicked()
    {
        cursors.remove(i);
        ui.close();
    }
    if !cursors.is_empty() && ui.button("Remove all cursors").clicked() {
        cursors.clear();
        ui.close();
    }
    bookmark
}

/// The change of a signal nearest to `x`, at most `tol` away, in `lanes`:
/// an event whose value differs from the one before it (the first event
/// too). Returns its x, the lane's name and the event's line.
fn snap_to_change(lanes: &[&Lane], x: f64, tol: f64) -> Option<(f64, String, LineNo)> {
    /// Events looked at per lane, at most (zoomed far out, many are near).
    const MAX_LOOK: usize = 4096;
    let mut best: Option<(f64, f64, &str, LineNo)> = None;
    for lane in lanes {
        let from = lane.xs.partition_point(|&v| v < x - tol);
        let to = lane.xs.partition_point(|&v| v <= x + tol).min(from + MAX_LOOK);
        for i in from..to {
            let changed = i == 0 || {
                let (a, b) = (lane.ys[i - 1], lane.ys[i]);
                a != b && !(a.is_nan() && b.is_nan())
            };
            let d = (lane.xs[i] - x).abs();
            if changed && best.is_none_or(|(bd, ..)| d < bd) {
                best = Some((d, lane.xs[i], &lane.name, lane.rows[i]));
            }
        }
    }
    best.map(|(_, at, name, row)| (at, name.to_owned(), row))
}

/// The y-axis menu of a number lane; `all` is the range of all its values.
fn y_axis_menu(ui: &mut egui::Ui, y: &mut YAxis, all: (f64, f64)) {
    ui.label(egui::RichText::new("Y axis").strong());
    if ui.radio(*y == YAxis::All, "Fit all values").clicked() {
        *y = YAxis::All;
    }
    if ui.radio(*y == YAxis::Visible, "Fit the visible values").clicked() {
        *y = YAxis::Visible;
    }
    let fixed = matches!(y, YAxis::Fixed(..));
    if ui.radio(fixed, "Fixed").clicked() && !fixed {
        *y = YAxis::Fixed(all.0, all.1);
    }
    if let YAxis::Fixed(lo, hi) = y {
        let speed = (*hi - *lo).abs().max(1.0) * 0.005;
        ui.horizontal(|ui| {
            ui.label("from");
            ui.add(egui::DragValue::new(lo).speed(speed));
            ui.label("to");
            ui.add(egui::DragValue::new(hi).speed(speed));
        });
        if *hi <= *lo {
            *hi = *lo + 1.0;
        }
    }
}

/// A number lane's markers: each value and label, remove; add one (at the
/// middle of `all`, the values' range).
fn markers_menu(ui: &mut egui::Ui, markers: &mut Vec<Marker>, all: (f64, f64)) {
    ui.label(egui::RichText::new("Markers").strong())
        .on_hover_text("Horizontal lines at chosen values: limits, thresholds");
    let speed = (all.1 - all.0).abs().max(1.0) * 0.005;
    let mut remove = None;
    for (i, m) in markers.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut m.value).speed(speed));
            ui.add(egui::TextEdit::singleline(&mut m.label).hint_text("label").desired_width(90.0));
            if ui.small_button("−").on_hover_text("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        markers.remove(i);
    }
    if ui.button("+ Add marker").clicked() {
        markers.push(Marker { value: (all.0 + all.1) / 2.0, label: String::new() });
    }
}

/// A number's state: a step line, at most one step per pixel column.
fn draw_steps(
    painter: &egui::Painter,
    lane: &Lane,
    area: Rect,
    events: std::ops::Range<usize>,
    to_px: impl Fn(f64) -> f32,
    to_py: impl Fn(f64) -> f32,
    color: Color32,
) {
    let (from, to) = (events.start, events.end);
    let stroke = Stroke::new(1.5, color);
    // A lane with defaults (dashed) or unset spans (none): its pieces, per
    // pixel column too.
    if lane.any_assumed() {
        let p = lane.pieces(from, to, (area.min.x, area.max.x), to_px, to_py);
        for [x, lo, hi] in p.strokes {
            painter.line_segment([pos2(x, lo), pos2(x, hi)], stroke);
        }
        for line in p.lines {
            painter.add(egui::Shape::line(line.into_iter().map(|(x, y)| pos2(x, y)).collect(), stroke));
        }
        for [(x0, y0), (x1, y1)] in p.dashed {
            painter.extend(egui::Shape::dashed_line(&[pos2(x0, y0), pos2(x1, y1)], stroke, 4.0, 3.0));
        }
        return;
    }
    // Per column: the range of values seen, one vertical stroke; a step
    // line through each column's last value (`nerka_core::plot::lane`).
    let steps = lane.steps(from, to, (area.min.x, area.max.x), to_px, to_py);
    for [x, lo, hi] in steps.strokes {
        painter.line_segment([pos2(x, lo), pos2(x, hi)], stroke);
    }
    painter.add(egui::Shape::line(steps.line.into_iter().map(|(x, y)| pos2(x, y)).collect(), stroke));
}

/// An enum's state: bands coloured by value, labelled where wide enough.
/// States too short to see are widened, lighter, under a notch; `ink` is
/// (grey for unset values, the panel's background, the notches).
#[allow(clippy::too_many_arguments)]
fn draw_bands(
    painter: &egui::Painter,
    lane: &Lane,
    area: Rect,
    from: usize,
    to: usize,
    to_px: impl Fn(f64) -> f32,
    font: &FontId,
    (mixed_color, bg, notch): (Color32, Color32, Color32),
) {
    let bands = lane.bands((area.min.x, area.max.x), from, to, to_px);
    // A state too short to see at this zoom (owner, 2026-11-20: easy to
    // miss an update): drawn at least SHORT_BAND wide, at full strength,
    // over its neighbours, centred where it was; several within a pixel
    // as a column split into their colours.
    let short = |from: f32, to: f32| {
        let mid = (from + to) / 2.0;
        let half = (to - from).max(SHORT_BAND) / 2.0;
        (mid - half, mid + half)
    };
    let mut on_top = Vec::new();
    for b in bands {
        match b {
            Band::Mixed { .. } => on_top.push(b),
            Band::Value { from, to, y, .. } if y.is_finite() && to - from < SHORT_BAND => on_top.push(b),
            // Unset (a lifecycle started, no default): no band.
            Band::Value { y, .. } if !y.is_finite() => {}
            Band::Value { from, to, y, assumed } => {
                let id = y as usize;
                let band = Rect::from_min_max(pos2(from, area.min.y), pos2(to, area.max.y));
                let c = crate::library::palette(id + 3);
                if assumed {
                    // A default: assumed, not from the log (owner, 2026-11-06).
                    painter.rect_filled(band, 0.0, c.gamma_multiply(0.15));
                    let s = Stroke::new(1.0, c);
                    let (t, b) = (area.min.y + 0.5, area.max.y - 0.5);
                    painter.extend(egui::Shape::dashed_line(&[pos2(from, t), pos2(to, t)], s, 4.0, 3.0));
                    painter.extend(egui::Shape::dashed_line(&[pos2(from, b), pos2(to, b)], s, 4.0, 3.0));
                } else {
                    painter.rect_filled(band, 0.0, c.gamma_multiply(0.45));
                }
                let label = &lane.labels[id];
                let label = if assumed { format!("{label} (default)") } else { label.clone() };
                if band.width() > 8.0 * label.chars().count() as f32 + 6.0 {
                    painter.text(
                        band.left_center() + vec2(3.0, 0.0),
                        Align2::LEFT_CENTER,
                        label,
                        font.clone(),
                        Color32::BLACK,
                    );
                }
            }
        }
    }
    // Widened (owner, 2026-11-20): lighter than a band of its real width,
    // on the panel's background (not mixed with its neighbours), and a
    // notch on the lane's top edge: shorter than drawn.
    let light = |c: Color32| c.gamma_multiply(0.3);
    let mut last_notch = f32::NEG_INFINITY;
    for b in on_top {
        let (a, z) = match b {
            Band::Value { from, to, .. } | Band::Mixed { from, to, .. } => short(from, to),
        };
        painter.rect_filled(Rect::from_min_max(pos2(a, area.min.y), pos2(z, area.max.y)), 0.0, bg);
        match b {
            Band::Value { y, assumed, .. } => {
                let c = crate::library::palette(y as usize + 3);
                let band = Rect::from_min_max(pos2(a, area.min.y), pos2(z, area.max.y));
                painter.rect_filled(band, 0.0, if assumed { c.gamma_multiply(0.15) } else { light(c) });
            }
            Band::Mixed { states, .. } => {
                let ids: Vec<u32> = states.iter().flatten().copied().collect();
                if ids.is_empty() {
                    // Only unset values: grey.
                    let band = Rect::from_min_max(pos2(a, area.min.y), pos2(z, area.max.y));
                    painter.rect_filled(band, 0.0, mixed_color.gamma_multiply(0.35));
                }
                // One stripe per value that occurred, top to bottom.
                let h = area.height() / ids.len().max(1) as f32;
                for (k, id) in ids.iter().enumerate() {
                    let top = area.min.y + k as f32 * h;
                    let band = Rect::from_min_max(pos2(a, top), pos2(z, top + h));
                    painter.rect_filled(band, 0.0, light(crate::library::palette(*id as usize + 3)));
                }
            }
        }
        // One notch per few pixels: many in a row read as one ridge.
        let mid = (a + z) / 2.0;
        if mid - last_notch >= NOTCH_GAP {
            last_notch = mid;
            let t = area.min.y;
            let tri = vec![pos2(mid - 4.0, t), pos2(mid + 4.0, t), pos2(mid, t + 6.0)];
            painter.add(egui::Shape::convex_polygon(tri, notch, Stroke::NONE));
        }
    }
}

/// Notches of widened states this far apart (points), at least.
const NOTCH_GAP: f32 = 6.0;

/// Narrower than this (points), an enum's state is drawn this wide.
const SHORT_BAND: f32 = 3.0;

/// The changes of an enum lane within an x range, when there are several:
/// what a hover near a crowded spot names.
#[derive(Debug, PartialEq)]
struct Hidden {
    /// Each value that came, with how many times, in the order first seen.
    states: Vec<(String, usize)>,
    changes: usize,
    /// From the first change to the last.
    span: f64,
}

impl Hidden {
    fn text(&self, is_time: bool) -> String {
        let states: Vec<String> = self.states.iter().map(|(s, n)| format!("{s} ×{n}")).collect();
        // On one time (or line): no zoom shows them apart, so it doesn't
        // say to zoom in (zooming in for them ran into the zoom's limit).
        if self.span == 0.0 {
            let when = if is_time { "at the same time" } else { "on the same line" };
            return format!("near here: {} ({} changes {when})", states.join(", "), self.changes);
        }
        format!(
            "near here: {} ({} changes in {}): zoom in to see them",
            states.join(", "),
            self.changes,
            duration(self.span, is_time)
        )
    }
}

/// [`Hidden`] of `lane` between `a` and `b` (none: fewer than two changes).
fn hidden_states(lane: &Lane, a: f64, b: f64) -> Option<Hidden> {
    /// Events looked at, at most (zoomed far out, a spot can hold many).
    const MAX_LOOK: usize = 100_000;
    let from = lane.xs.partition_point(|&v| v < a);
    let to = lane.xs.partition_point(|&v| v <= b).min(from + MAX_LOOK);
    let mut states: Vec<(String, usize)> = Vec::new();
    let (mut changes, mut first, mut last) = (0, f64::NAN, f64::NAN);
    for i in from..to {
        let y = lane.ys[i];
        let changed = i == 0 || lane.ys[i - 1].to_bits() != y.to_bits();
        if !changed || !y.is_finite() {
            continue;
        }
        changes += 1;
        first = if first.is_nan() { lane.xs[i] } else { first };
        last = lane.xs[i];
        let label = lane.labels.get(y as usize).cloned().unwrap_or_default();
        match states.iter_mut().find(|(s, _)| *s == label) {
            Some((_, n)) => *n += 1,
            None => states.push((label, 1)),
        }
    }
    (changes >= 2).then_some(Hidden { states, changes, span: last - first })
}

/// The events: a tick per pixel column that has one.
fn draw_ticks(
    painter: &egui::Painter,
    lane: &Lane,
    area: Rect,
    from: usize,
    to: usize,
    to_px: impl Fn(f64) -> f32,
    color: Color32,
) {
    for px in lane.ticks(from, to, to_px) {
        painter.line_segment([pos2(px, area.max.y - 6.0), pos2(px, area.max.y + 2.0)], Stroke::new(1.0, color));
    }
}

/// A round tick step near `raw`: seconds (1 µs … days) on a time axis,
/// 1-2-5 steps of lines otherwise.
fn nice_step(raw: f64, is_time: bool) -> f64 {
    const TIME: [f64; 22] = [
        1e-6, 2e-6, 5e-6, 1e-5, 2e-5, 5e-5, 1e-4, 2e-4, 5e-4, 1e-3, 2e-3, 5e-3, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0,
        2.0, 5.0, 10.0,
    ];
    const LONG: [f64; 9] = [15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0, 21_600.0];
    if is_time {
        if let Some(s) = TIME.iter().chain(LONG.iter()).find(|&&s| s >= raw) {
            return *s;
        }
        return (raw / 86_400.0).ceil() * 86_400.0;
    }
    let mag = 10f64.powf(raw.max(1.0).log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|&s| s >= raw).unwrap_or(10.0 * mag)
}

fn x_label(x: f64, step: f64, is_time: bool) -> String {
    if !is_time {
        return format!("{}", x as u64 + 1);
    }
    let digits = if step >= 1.0 { 0 } else { (-step.log10()).ceil() as usize };
    let s = format_time(x, digits);
    // Only the clock part: the date is in the tooltip.
    s.rsplit(' ').find(|p| p.contains(':')).unwrap_or(&s).to_owned()
}

/// A value for the y labels: short, without float noise.
fn short_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{v}")
    } else {
        format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short state near the pointer is named in the hover, with how many
    /// changes and over how long; a single change (two wide bands) isn't.
    #[test]
    fn short_states_near_the_pointer_are_named() {
        let labels = vec!["idle".to_owned(), "error".to_owned()];
        // idle, error at 10.00, idle at 10.04, error at 10.05, idle at 10.06.
        let xs = vec![0.0, 10.0, 10.04, 10.05, 10.06, 20.0];
        let ys = vec![0.0, 1.0, 0.0, 1.0, 0.0, 0.0];
        let n = xs.len();
        let lane = Lane::new(
            "st".into(),
            "st".into(),
            SignalKind::Enum,
            xs,
            ys,
            (0..n as u64).collect(),
            vec![false; n],
            labels,
        );
        let h = hidden_states(&lane, 9.9, 10.1).expect("several changes");
        assert_eq!(h.states, [("error".to_owned(), 2), ("idle".to_owned(), 2)]);
        assert_eq!(h.changes, 4);
        assert!((h.span - 0.06).abs() < 1e-9);
        assert!(h.text(false).starts_with("near here: error ×2, idle ×2 (4 changes in "), "{}", h.text(false));
        // Around the first change alone: nothing hidden.
        assert_eq!(hidden_states(&lane, -1.0, 1.0), None);
        // Drawn: the short ones become a mixed band naming both values.
        let bands = lane.bands((0.0, 200.0), 0, n, |x| x as f32 * 10.0);
        assert!(
            bands.iter().any(|b| matches!(b, Band::Mixed { states, .. } if states[..2] == [Some(1), Some(0)])),
            "{bands:?}"
        );
    }

    /// Cursors snap to where a value changes, not to an event that repeats
    /// it; the nearest change of the lanes given, within the tolerance.
    #[test]
    fn cursors_snap_to_the_nearest_change() {
        let lane = |name: &str, xs: &[f64], ys: &[f64]| {
            let n = xs.len();
            Lane::new(
                name.into(),
                name.into(),
                SignalKind::Num,
                xs.to_vec(),
                ys.to_vec(),
                (0..n as u64).collect(),
                vec![false; n],
                Vec::new(),
            )
        };
        // 0/1 signal: changes at 0 (its first event), 3 and 7; 1, 2, 5 repeat.
        let bit = lane("bit", &[0.0, 1.0, 2.0, 3.0, 5.0, 7.0], &[0.0, 0.0, 0.0, 1.0, 1.0, 0.0]);
        let other = lane("other", &[4.4], &[9.0]);
        assert_eq!(snap_to_change(&[&bit], 2.6, 0.5), Some((3.0, "bit".into(), 3)));
        assert_eq!(snap_to_change(&[&bit], 5.1, 0.5), None, "5 repeats the value: no change");
        assert_eq!(snap_to_change(&[&bit], 4.0, 0.5), None, "too far: placed where clicked");
        assert_eq!(snap_to_change(&[&bit, &other], 4.0, 0.5), Some((4.4, "other".into(), 0)));
        assert_eq!(snap_to_change(&[&bit, &other], 3.6, 0.8), Some((3.0, "bit".into(), 3)), "the nearer one");
        assert_eq!(snap_to_change(&[], 3.0, 1.0), None);
    }

    /// The plot's window opens where it was: maximized as it was left, else
    /// at its last position and size; a minimized window changes nothing.
    #[test]
    fn the_plot_window_placement_follows_the_window() {
        let rect = |x: f32, y: f32, w: f32, h: f32| Some(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)));
        let mut p = Placement::default();
        let normal = egui::ViewportInfo {
            maximized: Some(false),
            minimized: Some(false),
            outer_rect: rect(100.0, 50.0, 820.0, 430.0),
            inner_rect: rect(110.0, 80.0, 800.0, 400.0),
            ..Default::default()
        };
        p.update(&normal);
        assert_eq!(
            p,
            Placement {
                maximized: Some(false),
                pos: Some(egui::pos2(100.0, 50.0)),
                size: Some(egui::vec2(800.0, 400.0))
            }
        );
        let max =
            egui::ViewportInfo { maximized: Some(true), outer_rect: rect(0.0, 0.0, 1920.0, 1040.0), ..normal.clone() };
        p.update(&max);
        assert_eq!(p.maximized, Some(true));
        assert_eq!(p.size, Some(egui::vec2(800.0, 400.0)), "the size to go back to is kept");
        p.update(&egui::ViewportInfo { minimized: Some(true), maximized: Some(false), ..normal.clone() });
        assert_eq!(p.maximized, Some(true), "minimized: still maximized when shown again");
        let b = p.builder();
        assert_eq!(b.maximized, None, "maximized once shown, not when made");
        assert_eq!(b.position, Some(egui::pos2(100.0, 50.0)));
        assert_eq!(b.inner_size, Some(egui::vec2(800.0, 400.0)));
        assert_eq!(Placement::default().builder().inner_size, Some(egui::vec2(1100.0, 460.0)));
    }

    /// Review 2026-11-14, P2: a lane is built again only when what it shows
    /// changed (its signal's events, the clock); another lane plotted or
    /// unplotted, or a filter its signal doesn't follow, keeps it.
    #[test]
    fn lanes_are_built_again_only_when_their_signal_changes() {
        let text: String = (0..40).map(|i| format!("00:00:{i:02} v={i} w={}\n", i % 3)).collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        for spec in [r"t:time=/^(?<t>\S+)/", r"v=/v=(?<v>\d+)/", r"w:filtered=/w=(?<w>\d+)/"] {
            sig.set(SignalDef::parse_spec(spec).unwrap());
        }
        sig.collect(&file, &nerka_core::Progress::new()).unwrap();
        let clock = Clock::of(&file, &sig);
        let mut cache = HashMap::new();
        let mut state = PlotState::default();
        state.toggle("v");
        state.toggle("w");
        let kept_all = Arc::new(nerka_core::SearchResult { lines: (0..40).collect() });
        let kept_few = Arc::new(nerka_core::SearchResult { lines: (0..10).collect() });
        let mut views = crate::signals::Views::default();
        let mut lanes = |state: &PlotState, cache: &mut _, kept: &Arc<nerka_core::SearchResult>, sig: &Signals| {
            let mut series_of = |d: &SignalDef| views.series(d, &file, Some(kept), 1);
            let data = build(state, cache, sig, &file, &clock, &mut series_of, &mut build_here(&file)).unwrap();
            data.lanes.iter().map(|l| (l.signal.clone(), l.clone())).collect::<HashMap<_, _>>()
        };
        let first = lanes(&state, &mut cache, &kept_all, &sig);
        assert_eq!(first.len(), 2);
        // Another lane off: `v` stays as built.
        state.toggle("w");
        let second = lanes(&state, &mut cache, &kept_all, &sig);
        assert!(Arc::ptr_eq(&first["v"], &second["v"]));
        assert!(!cache.contains_key("w"), "what isn't plotted goes");
        state.toggle("w");
        // A filter: `v` (all lines) stays, `w` (filtered lines) is built again.
        let third = lanes(&state, &mut cache, &kept_all, &sig);
        let fourth = lanes(&state, &mut cache, &kept_few, &sig);
        assert!(Arc::ptr_eq(&first["v"], &fourth["v"]));
        assert!(!Arc::ptr_eq(&third["w"], &fourth["w"]));
        assert!(fourth["w"].xs.len() < third["w"].xs.len());
        // `v` defined again with another kind: built again.
        sig.set(SignalDef::parse_spec(r"v:enum=/v=(?<v>\d+)/").unwrap());
        sig.collect(&file, &nerka_core::Progress::new()).unwrap();
        let fifth = lanes(&state, &mut cache, &kept_few, &sig);
        assert!(!Arc::ptr_eq(&first["v"], &fifth["v"]));
        assert_eq!(fifth["v"].kind, SignalKind::Enum);
    }

    /// A lifecycle that failed (a field the file hasn't), a signal bound to
    /// it, a signal naming a field the file hasn't: each is left out and
    /// said, not waited for, and the other signals are plotted (owner,
    /// 2026-11-25: one such signal kept the whole plot "collecting").
    #[test]
    fn a_failed_signal_is_said_and_the_others_plotted() {
        let file = nerka_core::TextFile::from_bytes("t", b"s=up v=1\ns=down v=2\n".to_vec());
        let mut signals = Signals::default();
        for spec in [
            "lifecycle a: lines ecu == A; reset uptime",
            r"s:enum:per(a)=/s=(?<s>\w+)/",
            r"e=ecu == A AND /v=(?<e>\d+)/",
            r"v=/v=(?<v>\d+)/",
        ] {
            signals.set(SignalDef::parse_spec(spec).unwrap());
        }
        signals.collect(&file, &nerka_core::Progress::new()).ok();
        let try_build = |plotted: &[&str]| {
            let state = PlotState { plotted: plotted.iter().map(|p| p.to_string()).collect(), ..Default::default() };
            let mut series_of = |d: &SignalDef| d.cached_series(&file).map(Arc::new);
            build(
                &state,
                &mut HashMap::new(),
                &signals,
                &file,
                &Clock::of(&file, &signals),
                &mut series_of,
                &mut build_here(&file),
            )
        };
        let life = signals.get("a").unwrap().as_lifecycle().unwrap();
        assert!(life.lifecycles(&file, &nerka_core::Progress::new()).is_err());
        let data = try_build(&["v", "s", "a", "e"]).expect("the plot, without the failed ones");
        assert_eq!(data.lanes.len(), 1, "v alone");
        let failed: Vec<&str> = data.failed.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(failed, ["s", "a", "e"]);
        assert!(data.failed.iter().all(|(_, why)| why.contains("unknown field 'ecu'")), "{:?}", data.failed);
        // Nothing to plot but the failed: an empty plot that says why.
        let data = try_build(&["e"]).unwrap();
        assert!(data.lanes.is_empty() && data.failed.len() == 1);
    }

    /// A signal bound to a lifecycle of two ECUs: a lane per ECU, a
    /// default point (assumed) where each lifecycle starts, its events.
    #[test]
    fn a_bound_signal_resets_where_its_lifecycle_starts() {
        use nerka_core::input::dlt::writer::{Msg, Value};
        // (ecu, uptime in s, text): A reboots before line 4.
        let rows = [("A", 1.0, "s=up"), ("B", 1.0, "x"), ("A", 20.0, "s=down"), ("B", 21.0, "s=on"), ("A", 0.5, "y")];
        let mut bytes = Vec::new();
        for (i, (ecu, up, text)) in rows.iter().enumerate() {
            let mut m = Msg::log(nerka_core::Level::Info, ecu, "APP", "CTX", vec![Value::Str((*text).into()).into()]);
            m.secs = 1_760_000_000 + i as u32;
            m.timestamp = Some((up * 10_000.0) as u32);
            m.encode(&mut bytes);
        }
        let file = nerka_core::DltFile::from_bytes("t.dlt", bytes);
        let mut signals = Signals::default();
        for spec in
            ["lifecycle a: lines ecu == A; reset uptime", r"s:enum:per(a):default(idle)=ecu == A AND /s=(?<s>\w+)/"]
        {
            signals.set(SignalDef::parse_spec(spec).unwrap());
        }
        let d = signals.get("s").unwrap().clone();
        d.series(&file, &nerka_core::Progress::new()).unwrap();
        let state = PlotState { plotted: vec!["s".into()], ..Default::default() };
        let mut series_of = |d: &SignalDef| d.cached_series(&file).map(Arc::new);
        let data = build(
            &state,
            &mut HashMap::new(),
            &signals,
            &file,
            &Clock::of(&file, &signals),
            &mut series_of,
            &mut build_here(&file),
        )
        .unwrap();
        let lane = &data.lanes[0];
        let pts: Vec<(LineNo, bool)> = lane.rows.iter().copied().zip(lane.assumed.iter().copied()).collect();
        // Its events (A's lines); where A's second lifecycle starts, the
        // default (no point where an event is on the start line).
        assert_eq!((lane.name.as_str(), pts), ("s", vec![(0, false), (2, false), (4, true)]));
        assert_eq!(lane.labels[lane.ys[2] as usize], "idle");

        // A lifecycle plotted (owner, 2026-11-07: on and off in the plot):
        // no lane, its starts drawn; alone, the plot spans its lifecycles.
        let clock = Clock::of(&file, &signals);
        let state = PlotState { plotted: vec!["a".into()], ..Default::default() };
        let data = build(&state, &mut HashMap::new(), &signals, &file, &clock, &mut series_of, &mut build_here(&file))
            .unwrap();
        assert!(data.lanes.is_empty());
        let x = |r| clock.at(&file, None, r).unwrap();
        assert_eq!(data.full, (x(0), x(4)));
        let state = PlotState { plotted: vec!["a".into(), "s".into()], ..Default::default() };
        let data = build(&state, &mut HashMap::new(), &signals, &file, &clock, &mut series_of, &mut build_here(&file))
            .unwrap();
        assert_eq!(data.lanes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["s"]);
    }

    /// A right-click menu with a text field: clicking into the field keeps
    /// the menu open and typing reaches it (a plain context menu closes on
    /// that click).
    #[test]
    fn menus_with_fields_take_typing() {
        let typed = |with_fields: bool| {
            let ctx = egui::Context::default();
            let (mut text, mut field, mut t) = (String::new(), None::<Rect>, 0.0);
            let mut frame = |events: Vec<egui::Event>, text: &mut String, field: &mut Option<Rect>| {
                t += 1.0 / 60.0;
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
                let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let r = ui.allocate_rect(
                            Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0)),
                            egui::Sense::click(),
                        );
                        let menu = |ui: &mut egui::Ui| *field = Some(ui.text_edit_singleline(text).rect);
                        if with_fields {
                            r.context_menu_with_fields(menu);
                        } else {
                            r.context_menu(menu);
                        }
                    });
                });
                out.textures_delta.clear();
            };
            let button = |pos, button, pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let at = pos2(100.0, 100.0);
            let right = egui::PointerButton::Secondary;
            frame(vec![], &mut text, &mut field);
            frame(
                vec![egui::Event::PointerMoved(at), button(at, right, true), button(at, right, false)],
                &mut text,
                &mut field,
            );
            frame(vec![], &mut text, &mut field);
            let f = field.take()?;
            let left = egui::PointerButton::Primary;
            let c = f.center();
            frame(
                vec![egui::Event::PointerMoved(c), button(c, left, true), button(c, left, false)],
                &mut text,
                &mut field,
            );
            frame(vec![egui::Event::Text("note".into())], &mut text, &mut field);
            frame(vec![], &mut text, &mut field);
            Some((text, field.is_some()))
        };
        assert_eq!(typed(true), Some(("note".to_owned(), true)), "typed into, still open");
        let plain = typed(false);
        assert_ne!(plain, Some(("note".to_owned(), true)), "a plain context menu closes on the click: {plain:?}");
    }

    /// One frame of a plot of `@v` (one event per second) at 800 x 300.
    /// Review 2026-11-14: big lanes are built on a thread; meanwhile the
    /// plot says so (or keeps what it showed), then shows them as built
    /// here.
    #[test]
    fn big_lanes_are_built_on_a_thread() {
        let text: String = (0..500).map(|i| format!("v={}\n", i % 7)).collect();
        let file: Arc<dyn LogSource> = Arc::new(nerka_core::TextFile::from_bytes("t", text.into_bytes()));
        let mut sig = Signals::default();
        sig.set(SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        sig.collect(&*file, &nerka_core::Progress::new()).unwrap();
        let mut st = PlotState { thread_from: Some(0), ..Default::default() };
        st.toggle("v");
        let ctx = egui::Context::default();
        let held: std::cell::RefCell<Vec<Arc<SignalSeries>>> = Default::default();
        let run = |st: &mut PlotState, t: f64| {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 300.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    // A new Arc each frame, as the tab gives them, kept alive so
                    // their addresses differ (by address, each frame started a
                    // job of its own).
                    let mut series_of = |d: &SignalDef| {
                        let s = Arc::new(d.cached_series(&*file)?);
                        held.borrow_mut().push(s.clone());
                        Some(s)
                    };
                    let src = Source {
                        signals: &sig,
                        generation: 1,
                        file: &*file,
                        cursor: 0,
                        kept: 0,
                        series_of: &mut series_of,
                        in_window: false,
                        bookmarks: &[],
                        saved: &[],
                        owned: Some(file.clone()),
                    };
                    plot_panel(ui, st, src);
                });
            });
            full.textures_delta.clear();
        };
        run(&mut st, 0.0);
        assert!(st.data.is_none() && st.lane_job.is_some(), "on a thread");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut t = 0.0;
        while st.data.is_none() {
            assert!(std::time::Instant::now() < until, "the lanes never came");
            std::thread::sleep(std::time::Duration::from_millis(5));
            t += 0.1;
            run(&mut st, t);
        }
        let (_, data) = st.data.as_ref().unwrap();
        assert!(st.lane_job.is_none());
        assert_eq!(st.jobs_started, 1, "one job, however many frames");
        let here = nerka_core::plot::lane::lanes(
            "v",
            sig.get("v").unwrap(),
            &sig.get("v").unwrap().cached_series(&*file).unwrap(),
            &*file,
            &Clock::of(&*file, &sig),
            None,
        );
        assert_eq!((data.lanes[0].xs.clone(), data.lanes[0].ys.clone()), (here[0].xs.clone(), here[0].ys.clone()));
    }

    /// Bug (owner, 2026-11-16): with a check's signal plotted, a lane built
    /// on a thread never came ("Building the plot's lanes…" for ever): the
    /// check's events were new every frame, so each finished job looked
    /// out of date and another started.
    #[test]
    fn lanes_with_a_check_signal_come_from_one_job() {
        let text: String = (0..500)
            .map(|i| {
                if i % 50 == 0 {
                    "retry
"
                    .to_owned()
                } else {
                    format!(
                        "v={}
",
                        i % 7
                    )
                }
            })
            .collect();
        let file: Arc<dyn LogSource> = Arc::new(nerka_core::TextFile::from_bytes("t", text.into_bytes()));
        let mut sig = Signals::default();
        sig.set(SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        let mut checks = nerka_core::check::Checks::default();
        checks.set(nerka_core::check::CheckDef::parse_spec("retries: lines /retry/").unwrap());
        let lib = nerka_core::pack::Library::default();
        let sig = checks.run_all(&*file, &sig, &lib, &nerka_core::Progress::new()).unwrap().signals;
        sig.collect(&*file, &nerka_core::Progress::new()).unwrap();
        assert!(sig.get("retries").is_some_and(|d| d.is_check()));
        let mut st = PlotState { thread_from: Some(0), ..Default::default() };
        st.toggle("retries");
        st.toggle("v");
        let ctx = egui::Context::default();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut t = 0.0;
        while st.data.is_none() {
            assert!(std::time::Instant::now() < until, "the lanes never came ({} jobs)", st.jobs_started);
            t += 0.1;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 300.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() };
            ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut series_of = |d: &SignalDef| d.cached_series(&*file).map(Arc::new);
                    let src = Source {
                        signals: &sig,
                        generation: 1,
                        file: &*file,
                        cursor: 0,
                        kept: 0,
                        series_of: &mut series_of,
                        in_window: false,
                        bookmarks: &[],
                        saved: &[],
                        owned: Some(file.clone()),
                    };
                    plot_panel(ui, &mut st, src);
                });
            })
            .textures_delta
            .clear();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!((st.lane_count(), st.jobs_started), (2, 1));
    }

    fn frame(
        ctx: &egui::Context,
        t: f64,
        events: Vec<egui::Event>,
        st: &mut PlotState,
        sig: &Signals,
        file: &dyn LogSource,
    ) -> Output {
        frame_shapes(ctx, t, events, st, sig, file).0
    }

    /// [`frame`], and where each text was drawn.
    fn frame_shapes(
        ctx: &egui::Context,
        t: f64,
        events: Vec<egui::Event>,
        st: &mut PlotState,
        sig: &Signals,
        file: &dyn LogSource,
    ) -> (Output, Vec<(String, Rect)>) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 300.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
        let mut out = Output::default();
        let mut full = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut series_of = |d: &SignalDef| d.cached_series(file).map(Arc::new);
                let src = Source {
                    signals: sig,
                    generation: 1,
                    file,
                    cursor: 0,
                    kept: 0,
                    series_of: &mut series_of,
                    in_window: false,
                    bookmarks: &[],
                    saved: &[],
                    owned: None,
                };
                out = plot_panel(ui, st, src);
            });
        });
        full.textures_delta.clear();
        let texts = full
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        (out, texts)
    }

    /// Owner, 2026-12-06: a lane is removed from the plot itself, by the
    /// menu on its name; the other lanes stay. With nothing left, the
    /// plot says how to plot.
    #[test]
    fn a_lane_is_removed_from_its_menu() {
        let file = nerka_core::TextFile::from_bytes("t", b"v=1 w=5\nv=2 w=6\n".to_vec());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"w=/w=(?<w>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("v");
        st.toggle("w");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 0.1;
            frame_shapes(&ctx, t, events, st, &sig, &file).1
        };
        let at =
            |texts: &[(String, Rect)], what: &str| {
                texts.iter().find(|(s, _)| s.contains(what)).map(|(_, r)| r.center()).unwrap_or_else(|| {
                    panic!("{what:?} not drawn: {:?}", texts.iter().map(|(s, _)| s).collect::<Vec<_>>())
                })
            };
        let click = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (right, left) = (egui::PointerButton::Secondary, egui::PointerButton::Primary);
        let mut remove = |name: &str, st: &mut PlotState| {
            let texts = step(vec![], st);
            let p = at(&texts, name);
            step(vec![egui::Event::PointerMoved(p), click(p, right, true)], st);
            step(vec![click(p, right, false)], st);
            let texts = step(vec![], st);
            let b = at(&texts, "Remove from the plot");
            step(vec![egui::Event::PointerMoved(b), click(b, left, true)], st);
            step(vec![click(b, left, false)], st);
            // Applied at the next frame (the click asked for one).
            step(vec![], st)
        };
        remove("@v", &mut st);
        assert_eq!(st.plotted, ["w"]);
        assert_eq!(st.lane_count(), 1, "the other lane stays");
        let texts = remove("@w", &mut st);
        assert!(st.plotted.is_empty());
        at(&texts, "Nothing plotted");
    }

    /// Owner, 2026-11-20: nerka froze while a cursor was dragged across
    /// lanes. A cursor dragged over enum lanes with short states and a
    /// number lane, frame by frame, back and forth: every frame returns.
    #[test]
    fn dragging_a_cursor_across_lanes_keeps_going() {
        let text: String = (0..3000)
            .map(|i| {
                // A state every 10 s, with a 0.1 s blip now and then.
                let s = if i % 97 == 0 {
                    "error"
                } else if (i / 100) % 2 == 0 {
                    "idle"
                } else {
                    "busy"
                };
                format!("{:02}:{:02}:{:02}.{} st={s} v={}\n", i / 36000, (i / 600) % 60, (i / 10) % 60, i % 10, i % 13)
            })
            .collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"st:enum=/st=(?<st>\w+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("st");
        st.toggle("v");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        let (x0, x1) = st.data.as_ref().map(|(_, d)| d.full).expect("built");
        st.cursors = vec![x0 + (x1 - x0) * 0.25];
        step(vec![], &mut st);
        // The cursor's pixel: where its line is drawn.
        let w = 800.0 - GUTTER - 20.0;
        let px = |x: f64| GUTTER + 8.0 + ((x - x0) / (x1 - x0)) as f32 * w;
        let start = pos2(px(st.cursors[0]), 120.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let began = std::time::Instant::now();
        step(vec![egui::Event::PointerMoved(start), button(start, true)], &mut st);
        for k in 0..400 {
            // Right and left over the whole width, up and down over the lanes.
            let f = (k as f32 / 400.0 * std::f32::consts::TAU * 2.0).sin() * 0.5 + 0.5;
            let p = pos2(GUTTER + 10.0 + f * (w - 20.0), 60.0 + (k % 60) as f32 * 3.0);
            step(vec![egui::Event::PointerMoved(p)], &mut st);
        }
        let dragged = st.cursors[0];
        step(vec![button(start, false)], &mut st);
        assert!(began.elapsed() < std::time::Duration::from_secs(20), "{:?}", began.elapsed());
        assert!((dragged - x0 - (x1 - x0) * 0.25).abs() > (x1 - x0) * 0.01, "the cursor moved: {dragged}");
    }

    /// What a plot of N FIBEX argument signals costs on a big capture: the
    /// lanes' build and a frame (layout, shapes, tessellation) at full
    /// zoom and zoomed in. `NERKA_PERF_FILE=big.pcap NERKA_PERF_FIBEX=big.xml
    /// cargo test --release -p nerka-gui perf_big_plot -- --ignored --nocapture`
    /// (files from `gen_fibex_dlt`; `NERKA_PERF_N`, default 30).
    #[test]
    #[ignore = "needs a big file"]
    fn perf_big_plot() {
        use std::time::Instant;
        let (Ok(path), Ok(fx)) = (std::env::var("NERKA_PERF_FILE"), std::env::var("NERKA_PERF_FIBEX")) else {
            return;
        };
        let n: usize = std::env::var("NERKA_PERF_N").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
        let cat = Arc::new(nerka_core::Fibex::load(&[std::path::PathBuf::from(fx)]).unwrap());
        let mut options = nerka_core::OpenOptions { fibex: Some(cat.clone()), ..Default::default() };
        options.capture.unpack.dir = nerka_core::cache_dir();
        let p = nerka_core::Progress::new();
        let t = Instant::now();
        let file = nerka_core::open_with(&path, &options, &p).unwrap();
        eprintln!("open {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        let mut args: Vec<_> = cat.arguments().into_iter().filter(|a| a.ty.kind() == SignalKind::Num).collect();
        args.sort_by_key(|a| (a.mid, a.index));
        args.truncate(n);
        let mut sig = Signals::default().for_source(&*file);
        let mut st = PlotState::default();
        // `NERKA_PERF_PER=1`: each signal bound to a lifecycle (one starts
        // at each of the rarest message), default 0: lanes with defaults.
        let per = std::env::var("NERKA_PERF_PER").is_ok_and(|v| v == "1");
        if per {
            let rare = cat.arguments().iter().map(|a| a.mid).max().unwrap();
            sig.set(SignalDef::parse_spec(&format!("lifecycle boot: start mid == {rare}")).unwrap());
            // Its starts plotted too (all drawn, they crashed the GPU).
            st.toggle("boot");
        }
        for a in &args {
            let q = format!("mid == {} AND ecu == \"{}\"", a.mid, a.ecu.as_deref().unwrap_or("ECU1"));
            let mut d = SignalDef::argument(&a.name, a.ty.kind(), &q, a.index, "perf").unwrap();
            if per {
                d = d.with_per(Some("boot")).with_default(Some("0")).unwrap();
            }
            sig.set(d);
            st.toggle(&a.name.to_ascii_lowercase());
        }
        let t = Instant::now();
        sig.collect(&*file, &p).unwrap();
        eprintln!("series {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0));
        let mut time = 0.0;
        // One frame as the tab draws it; its ui time in ms.
        let mut run = |label: &str, events: Vec<egui::Event>, st: &mut PlotState, sig: &Signals, gen_: u64, kept| {
            time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
            let t = Instant::now();
            let full = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut series_of = |d: &SignalDef| d.cached_series(&*file).map(Arc::new);
                    let src = Source {
                        signals: sig,
                        generation: gen_,
                        file: &*file,
                        cursor: 0,
                        kept,
                        series_of: &mut series_of,
                        in_window: false,
                        bookmarks: &[],
                        saved: &[],
                        owned: None,
                    };
                    plot_panel(ui, st, src);
                });
            });
            let ui_ms = t.elapsed().as_secs_f64() * 1e3;
            let shapes = full.shapes.len();
            let t = Instant::now();
            let meshes = ctx.tessellate(full.shapes, full.pixels_per_point);
            let verts: usize = meshes
                .iter()
                .map(|m| match &m.primitive {
                    egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                    _ => 0,
                })
                .sum();
            let lanes = st.data.as_ref().map_or(0, |(_, d)| d.lanes.len());
            eprintln!(
                "{label}: ui {ui_ms:.0} ms, tessellate {:.0} ms, {lanes} lanes, {shapes} shapes, {verts} vertices",
                t.elapsed().as_secs_f64() * 1e3
            );
            ui_ms
        };
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        let mut gen_ = 1;
        run("first frame (builds the lanes)", vec![], &mut st, &sig, gen_, 0);
        let at = pos2(GUTTER + 600.0, 300.0);
        run("pointer moved, full zoom", vec![egui::Event::PointerMoved(at)], &mut st, &sig, gen_, 0);
        run("pointer moved, full zoom", vec![egui::Event::PointerMoved(at + vec2(5.0, 0.0))], &mut st, &sig, gen_, 0);
        let full = st.data.as_ref().map(|(_, d)| d.full).unwrap();
        st.range = Some((full.0, full.0 + (full.1 - full.0) / 100.0));
        run("zoomed to 1 %", vec![egui::Event::PointerMoved(at)], &mut st, &sig, gen_, 0);
        st.range = Some((full.0, full.0 + (full.1 - full.0) / 10_000.0));
        run("zoomed to 0.01 %", vec![egui::Event::PointerMoved(at)], &mut st, &sig, gen_, 0);
        st.range = None;

        // One change after the plot is up, then frames until it shows again.
        eprintln!("-- changes (full zoom)");
        let rare = args.last().unwrap().name.to_ascii_lowercase();
        let frequent = args[0].name.to_ascii_lowercase();
        // A lane off and on again: the signal stays, its events are cached.
        for name in [&rare, &frequent] {
            st.toggle(name);
            run(&format!("lane {name} off"), vec![], &mut st, &sig, gen_, 0);
            st.toggle(name);
            run(&format!("lane {name} on"), vec![], &mut st, &sig, gen_, 0);
        }
        // A FIBEX signal ticked and plotted, then unticked: as the GUI's
        // `refresh_signals`, the tab's signals are built again from the
        // picks; the background job collects every signal's events (cached
        // ones at once); the plot waits for them.
        let make = |picks: &[nerka_core::Argument], old: &Signals| {
            let mut s = Signals::default().for_source(&*file);
            for a in picks {
                let q = format!("mid == {} AND ecu == \"{}\"", a.mid, a.ecu.as_deref().unwrap_or("ECU1"));
                s.set(SignalDef::argument(&a.name, a.ty.kind(), &q, a.index, "perf").unwrap());
            }
            s.adopt_caches(old);
            s
        };
        let collect = |s: &Signals| {
            let c = Instant::now();
            s.collect(&*file, &p).unwrap();
            eprintln!("  events collected: {:.0} ms", ms(c));
        };
        let mut picks = args.clone();
        let mut more: Vec<_> = cat.arguments().into_iter().filter(|a| a.ty.kind() == SignalKind::Num).collect();
        more.sort_by_key(|a| (a.mid, a.index));
        for a in [&more[n], &more[more.len() - 1]] {
            let name = a.name.to_ascii_lowercase();
            let t = Instant::now();
            picks.push(a.clone());
            sig = make(&picks, &sig);
            st.toggle(&name);
            gen_ += 1;
            run(&format!("signal {name} added (waiting)"), vec![], &mut st, &sig, gen_, 0);
            collect(&sig);
            run(&format!("signal {name} added (built)"), vec![], &mut st, &sig, gen_, 0);
            eprintln!("  => plot again after {:.0} ms", ms(t));
            let t = Instant::now();
            picks.pop();
            sig = make(&picks, &sig);
            st.toggle(&name);
            gen_ += 1;
            run(&format!("signal {name} removed (waiting)"), vec![], &mut st, &sig, gen_, 0);
            collect(&sig);
            run(&format!("signal {name} removed (built)"), vec![], &mut st, &sig, gen_, 0);
            eprintln!("  => plot again after {:.0} ms", ms(t));
        }
        // A filter applied: the result is new, so is the plot's key.
        for q in ["ecu == ECU1", &format!("@{frequent} > 100")] {
            let t = Instant::now();
            let f = nerka_core::Filter::Query(nerka_core::Query::compile_in(q, file.schema(), &sig).unwrap());
            let r = Arc::new(nerka_core::search(&*file, &f, &p).unwrap());
            eprintln!("filter {q}: {:.0} ms, {} rows", ms(t), r.lines.len());
            run(&format!("filter {q} applied"), vec![], &mut st, &sig, gen_, Arc::as_ptr(&r) as usize);
            eprintln!("  => plot again after {:.0} ms", ms(t));
        }
    }

    #[test]
    fn wheel_zooms_drag_pans_click_goes_to_an_event() {
        let text: String = (0..100)
            .map(|i| {
                format!(
                    "00:{:02}:{:02} v={}
",
                    i / 60,
                    i % 60,
                    i % 7
                )
            })
            .collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("v");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        let full = st.data.as_ref().map(|(_, d)| d.full).expect("built");
        assert_eq!(full, (0.0, 99.0), "x is the captured time");
        assert!(st.range.is_none());
        let at = pos2(GUTTER + 300.0, 40.0);
        step(vec![egui::Event::PointerMoved(at)], &mut st);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 2.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        step(vec![wheel], &mut st);
        let (x0, x1) = st.range.expect("zoomed in");
        assert!((x1 - x0 - 99.0 * 0.64).abs() < 1e-6, "{x0} {x1}");
        assert!(x0 > 0.0 && x1 < 99.0, "around the pointer");
        // A click goes to the nearest event.
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        step(vec![button(true)], &mut st);
        let out = step(vec![button(false)], &mut st);
        let x = x0 + 300.0 / (800.0 - 8.0 - GUTTER as f64) * (x1 - x0);
        assert_eq!(out.goto, Some(x.round() as LineNo));
        // Dragging right shows earlier times.
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let to = at + vec2(120.0, 0.0);
        step(vec![press(at, true)], &mut st);
        for k in 1..=6 {
            step(vec![egui::Event::PointerMoved(at + vec2(20.0 * k as f32, 0.0))], &mut st);
        }
        step(vec![press(to, false)], &mut st);
        let (y0, y1) = st.range.unwrap();
        assert!(y0 < x0 && (y1 - y0 - (x1 - x0)).abs() < 1e-9, "{y0} {y1}");
    }

    /// The zoom's limit: where an f64 runs out at the times in view (a step
    /// per point), and there the view stays as it is.
    #[test]
    fn the_zoom_stops_where_the_times_run_out() {
        let t = 1_795_428_010.0f64; // 2026-11-23, in seconds since 1970
        let step = f64::from_bits(t.to_bits() + 1) - t;
        let min = min_span((t, t + 1.0), 656.0);
        assert!((min - 656.0 * step).abs() < 1e-12, "{min}");
        // Times from 0: the fixed limit.
        assert_eq!(min_span((0.0, 99.0), 656.0), MIN_SPAN);
        // In by notches around a point a quarter in: never narrower, the
        // point keeps its place, and at the limit nothing changes.
        let mut r = (t, t + 1.0);
        let at = t + 0.25;
        for _ in 0..60 {
            let next = zoom_range(r, at, 0.8, min);
            assert!(next.1 - next.0 >= min * 0.999, "{next:?}");
            assert!(((at - next.0) / (next.1 - next.0) - 0.25).abs() < 0.01, "{next:?}");
            r = next;
        }
        assert_eq!(zoom_range(r, at, 0.8, min), r, "at the limit it stays");
        assert_eq!(zoom_range(r, at, 0.5, min), r);
        // Out again: wider.
        let out = zoom_range(r, at, 1.25, min);
        assert!(out.1 - out.0 > r.1 - r.0);
    }

    fn wheel_notches(y: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn primary(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Owner, 2026-11-23: zoomed in far, the plot didn't pan. Times since
    /// 1970 (a dated log, DLT): the wheel went on to a span of two f64
    /// steps (0.5 µs), where a drag's step per frame was finer than an f64
    /// holds there and was lost. Now the zoom stops at a step per point and
    /// a slow drag (a point per frame) pans it.
    #[test]
    fn zoomed_in_far_a_dated_plot_still_pans() {
        let text: String =
            (0..200).map(|i| format!("2026-11-23 10:00:{:02}.{}00000 v={}\n", i / 10, i % 10, i % 7)).collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+ \S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("v");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        let full = st.data.as_ref().map(|(_, d)| d.full).expect("built");
        assert!(full.0 > 1e9, "times since 1970: {full:?}");
        let at = pos2(GUTTER + 300.0, 60.0);
        step(vec![egui::Event::PointerMoved(at)], &mut st);
        for _ in 0..40 {
            step(vec![wheel_notches(3.0)], &mut st);
        }
        let (x0, x1) = st.range.expect("zoomed in");
        // The plot is 656 points wide here.
        let w = 656.0;
        let min = min_span((x0, x1), w);
        assert!(x1 - x0 >= min * 0.99 && x1 - x0 < min * 1.1, "at the limit: {}", x1 - x0);
        step(vec![wheel_notches(3.0)], &mut st);
        assert_eq!(st.range, Some((x0, x1)), "more notches: the same view");
        // A point per frame, 40 to the right: earlier times by 40 points.
        step(vec![primary(at, true)], &mut st);
        for k in 1..=40 {
            step(vec![egui::Event::PointerMoved(at + vec2(k as f32, 0.0))], &mut st);
        }
        step(vec![primary(at + vec2(40.0, 0.0), false)], &mut st);
        let (y0, y1) = st.range.unwrap();
        let want = 40.0 * (x1 - x0) / w;
        assert!(((x0 - y0) - want).abs() < want * 0.05, "panned {} of {want}", x0 - y0);
        assert!(((y1 - y0) - (x1 - x0)).abs() <= 4.0 * (x1 - x0) / w, "the zoom stays");
    }

    /// Owner, 2026-11-23: an enum with several values on one time, zoomed
    /// in: the view was unstable. The hover said to zoom in to see them, so
    /// the wheel went to the zoom's limit, where each notch drew one frame
    /// zoomed further and the next went back. Now the view stays at the
    /// limit with the column under the pointer, pans there, and the hover
    /// says they came at the same time.
    #[test]
    fn values_on_one_time_zoomed_in_keep_the_view_still() {
        let mut text = String::new();
        for i in 0..100 {
            let s = ["idle", "busy"][(i / 20) % 2];
            text.push_str(&format!("00:00:{:02}.{} st={s}\n", i / 10, i % 10));
            if i == 50 {
                for s in ["a", "b", "c", "d"] {
                    text.push_str(&format!("00:00:05.0 st={s}\n"));
                }
            }
        }
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"st:enum=/st=(?<st>\w+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("st");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        let full = st.data.as_ref().map(|(_, d)| d.full).expect("built");
        assert_eq!(full, (0.0, 9.9));
        // The pointer on the values at 5.0 (the plot starts at GUTTER + 8).
        let w = 656.0;
        let at = pos2(GUTTER + 8.0 + (5.0 / 9.9 * w) as f32, 60.0);
        step(vec![egui::Event::PointerMoved(at)], &mut st);
        let mut seen = Vec::new();
        for _ in 0..120 {
            step(vec![wheel_notches(1.0)], &mut st);
            seen.push(st.range.expect("zoomed in"));
        }
        let limit = seen[seen.len() - 1];
        assert!((limit.1 - limit.0 - MIN_SPAN).abs() < 1e-12, "{limit:?}");
        // Where the pointer is stays under it (5.0 s, to an f32 point's precision).
        let x_at = (at.x - (GUTTER + 8.0)) as f64 / w * 9.9;
        assert!((x_at - 5.0).abs() < 1e-5 && limit.0 <= x_at && x_at <= limit.1, "{x_at} {limit:?}");
        let first = seen.iter().position(|r| *r == limit).expect("reached");
        assert!(seen[first..].iter().all(|r| *r == limit), "at the limit the view stays");
        // Panned there: 20 points right, earlier by 20 points' time.
        step(vec![primary(at, true)], &mut st);
        for k in 1..=10 {
            step(vec![egui::Event::PointerMoved(at + vec2(2.0 * k as f32, 0.0))], &mut st);
        }
        step(vec![primary(at + vec2(20.0, 0.0), false)], &mut st);
        let (y0, _) = st.range.unwrap();
        let want = 20.0 * MIN_SPAN / w;
        assert!(((limit.0 - y0) - want).abs() < want * 0.05, "panned {} of {want}", limit.0 - y0);
        // The hover: on one time, not "zoom in".
        let lane = &st.data.as_ref().unwrap().1.lanes[0];
        let h = hidden_states(lane, 4.999, 5.001).expect("several");
        assert_eq!(h.text(true), "near here: a ×1, b ×1, c ×1, d ×1 (4 changes at the same time)");
    }

    #[test]
    fn many_lanes_keep_their_height_and_scroll() {
        let text: String = (0..50)
            .map(|i| {
                format!(
                    "00:00:{i:02} {}
",
                    (0..12).map(|k| format!("v{k}={i}")).collect::<Vec<_>>().join(" ")
                )
            })
            .collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        let mut st = PlotState::default();
        for k in 0..12 {
            sig.set(nerka_core::SignalDef::parse_spec(&format!(r"v{k}=/v{k}=(?<v{k}>\d+)/")).unwrap());
            st.toggle(&format!("v{k}"));
        }
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        assert_eq!(st.data.as_ref().map(|(_, d)| d.lanes.len()), Some(12));
        assert!(st.data.as_ref().unwrap().1.lanes.iter().all(|l| l.xs.len() == 50), "every lane has its events");
        let wheel = |y| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        // The wheel over the names scrolls the lanes, not the x axis.
        let names = pos2(40.0, 120.0);
        step(vec![egui::Event::PointerMoved(names)], &mut st);
        step(vec![wheel(-3.0)], &mut st);
        assert!(st.range.is_none(), "no zoom");
        assert_eq!(st.scroll, 3.0 * LANE_MIN / 2.0, "lanes are at their least height");
        // Not past the last lane.
        for _ in 0..20 {
            step(vec![wheel(-3.0)], &mut st);
        }
        let plot_h = st.scroll;
        assert!(plot_h > 0.0 && plot_h < 12.0 * LANE_MIN, "{plot_h}");
        step(vec![wheel(30.0)], &mut st);
        assert_eq!(st.scroll, 0.0);
        // Over the plot, the wheel still zooms.
        step(vec![egui::Event::PointerMoved(pos2(GUTTER + 200.0, 120.0))], &mut st);
        step(vec![wheel(1.0)], &mut st);
        assert!(st.range.is_some() && st.scroll == 0.0);
        // Dragging up scrolls down through the lanes, the x range stays.
        let range = st.range;
        let at = pos2(GUTTER + 200.0, 200.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        step(vec![button(at, true)], &mut st);
        for k in 1..=5 {
            step(vec![egui::Event::PointerMoved(at - vec2(0.0, 10.0 * k as f32))], &mut st);
        }
        step(vec![button(at - vec2(0.0, 50.0), false)], &mut st);
        assert_eq!(st.range, range);
        assert!(st.scroll > 30.0 && st.scroll <= 50.0, "{}", st.scroll);
    }

    #[test]
    fn dragging_a_time_cursor_moves_it_not_the_view() {
        let text: String = (0..100)
            .map(|i| {
                format!(
                    "00:{:02}:{:02} v={}
",
                    i / 60,
                    i % 60,
                    i % 7
                )
            })
            .collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let mut st = PlotState::default();
        st.toggle("v");
        st.cursors = vec![49.5];
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut step = |events, st: &mut PlotState| {
            t += 1.0 / 60.0;
            frame(&ctx, t, events, st, &sig, &file)
        };
        step(vec![], &mut st);
        let w = 800.0 - 8.0 - GUTTER;
        let at = pos2(GUTTER + w / 2.0, 60.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        step(vec![egui::Event::PointerMoved(at)], &mut st);
        step(vec![button(at, true)], &mut st);
        for k in 1..=5 {
            step(vec![egui::Event::PointerMoved(at + vec2(10.0 * k as f32, 0.0))], &mut st);
        }
        step(vec![button(at + vec2(50.0, 0.0), false)], &mut st);
        assert!(st.range.is_none(), "the view didn't pan");
        let moved = st.cursors[0] - 49.5;
        assert!((moved - 50.0 / w as f64 * 99.0).abs() < 0.5, "{moved}");
    }

    /// Two bookmarks on one x: their tags stack, each shows its name, and a
    /// click on each goes to its own line.
    #[test]
    fn bookmarks_on_one_x_are_two() {
        // Two lines a second: lines 50 and 51 are both at 00:00:25.
        let text: String = (0..100).map(|i| format!("00:{:02}:{:02} v={}\n", i / 120, i / 2 % 60, i % 7)).collect();
        let file = nerka_core::TextFile::from_bytes("t", text.into_bytes());
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"t:time=/^(?<t>\S+)/").unwrap());
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        for d in sig.iter() {
            d.series(&file, &nerka_core::Progress::new()).unwrap();
        }
        let marks = [
            Bookmark { line: 50, name: "B1".into(), note: "first".into(), annotation: false },
            Bookmark { line: 51, name: "B2".into(), note: "second".into(), annotation: true },
        ];
        let mut st = PlotState::default();
        st.toggle("v");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut scope = egui::Id::NULL;
        let mut step = |events: Vec<egui::Event>, st: &mut PlotState| {
            t += 1.0 / 60.0;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 300.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = Output::default();
            let mut full = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut series_of = |d: &SignalDef| d.cached_series(&file).map(Arc::new);
                    let src = Source {
                        signals: &sig,
                        generation: 1,
                        file: &file,
                        cursor: 0,
                        kept: 0,
                        series_of: &mut series_of,
                        in_window: false,
                        bookmarks: &marks,
                        saved: &[],
                        owned: None,
                    };
                    scope = ui.scope_id();
                    out = plot_panel(ui, st, src);
                });
            });
            full.textures_delta.clear();
            (out, scope)
        };
        step(vec![], &mut st);
        let (_, scope) = step(vec![], &mut st);
        let tag = |line: LineNo| ctx.read_response(scope.with(("bookmark", line))).expect("a tag").rect;
        let (b1, b2) = (tag(50), tag(51));
        assert!((b1.min.x - b2.min.x).abs() < 1.0, "one x: {b1:?} {b2:?}");
        assert!(b2.min.y >= b1.max.y, "B2 is a row below B1: {b1:?} {b2:?}");
        let name_w =
            ctx.fonts_mut(|f| f.layout_no_wrap("🔖B1".into(), FontId::monospace(11.0), Color32::WHITE).size().x);
        assert!(b1.width() >= name_w && b2.width() >= name_w, "names show: {b1:?} {b2:?}");
        for (line, r) in [(50, b1), (51, b2)] {
            let at = r.center();
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            step(vec![egui::Event::PointerMoved(at)], &mut st);
            step(vec![button(true)], &mut st);
            let (out, _) = step(vec![button(false)], &mut st);
            assert_eq!(out.goto, Some(line), "the click on its tag");
        }
        // B2 is an agent's annotation: its own checkbox hides it, and only it.
        let drawn = |line: LineNo| ctx.read_response(scope.with(("bookmark", line))).is_some();
        st.hide_annotations = true;
        step(vec![], &mut st);
        step(vec![], &mut st);
        assert!(drawn(50) && !drawn(51), "annotations hidden");
        (st.hide_annotations, st.hide_bookmarks) = (false, true);
        step(vec![], &mut st);
        step(vec![], &mut st);
        assert!(!drawn(50) && drawn(51), "bookmarks hidden");
    }

    #[test]
    fn delta_labels_too_long_for_their_span_go_below() {
        // Wide spans: in them. A narrow one: the row below; the next narrow
        // one beside it there if it clears, else a row further; none left:
        // no row.
        assert_eq!(dt_rows(&[(0.0, 100.0, 40.0), (100.0, 200.0, 40.0)], 2), [Some(0), Some(0)]);
        assert_eq!(dt_rows(&[(0.0, 10.0, 40.0), (200.0, 210.0, 40.0)], 2), [Some(1), Some(1)]);
        assert_eq!(dt_rows(&[(0.0, 10.0, 40.0), (10.0, 20.0, 40.0), (20.0, 30.0, 40.0)], 2), [Some(1), Some(2), None]);
        assert_eq!(dt_rows(&[(0.0, 10.0, 40.0), (10.0, 300.0, 40.0)], 2), [Some(1), Some(0)]);
    }

    #[test]
    fn tags_stack_where_they_would_hide_a_name() {
        // Apart: one row; on one x or a few px apart: rows down; a row is
        // used again where it is free.
        assert_eq!(stack_tags(&[(0.0, 20.0), (40.0, 20.0)], 4), [0, 0]);
        assert_eq!(stack_tags(&[(0.0, 20.0), (0.0, 20.0), (3.0, 20.0), (30.0, 20.0)], 4), [0, 1, 2, 0]);
        // More than the rows: the one that frees first.
        assert_eq!(stack_tags(&[(0.0, 20.0), (1.0, 20.0), (2.0, 20.0)], 2), [0, 1, 0]);
        assert_eq!(stack_tags(&[(0.0, 20.0), (1.0, 20.0)], 0), [0, 0]);
    }

    #[test]
    fn every_plotted_lifecycle_has_its_labels() {
        // Two ECUs booting at one x: both named, a row each (U1).
        assert_eq!(life_label_rows(&[(0, 10.0, 30.0), (1, 10.0, 30.0)], 4), [Some(0), Some(1)]);
        // In its row, a label that would run into the one before is left out.
        assert_eq!(life_label_rows(&[(0, 10.0, 30.0), (0, 20.0, 30.0), (0, 60.0, 30.0)], 4), [Some(0), None, Some(0)]);
        // More lifecycles than rows: the last row is shared.
        assert_eq!(life_label_rows(&[(0, 0.0, 9.0), (1, 0.0, 9.0), (2, 0.0, 9.0)], 2), [Some(0), Some(1), None]);
        assert_eq!(life_label_rows(&[(3, 0.0, 9.0)], 0), [Some(0)]);
    }

    /// The plot's ✖ closes it; with nothing plotted it says how to plot.
    #[test]
    fn the_plot_closes_and_keeps_its_lanes() {
        let file = nerka_core::TextFile::from_bytes(
            "t",
            b"v=1
v=2
"
            .to_vec(),
        );
        let mut sig = Signals::default();
        sig.set(nerka_core::SignalDef::parse_spec(r"v=/v=(?<v>\d+)/").unwrap());
        let mut st = PlotState::default();
        st.toggle("v");
        assert!(st.shown, "plotting shows it");
        let ctx = egui::Context::default();
        let at = pos2(783.0, 17.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, 0.0, vec![egui::Event::PointerMoved(at)], &mut st, &sig, &file);
        frame(&ctx, 0.1, vec![click(true)], &mut st, &sig, &file);
        let out = frame(&ctx, 0.2, vec![click(false)], &mut st, &sig, &file);
        assert!(out.close, "✖ at the right of the header");
        assert_eq!(st.plotted, ["v"]);

        let layout = st.layout("p");
        let mut empty = PlotState::default();
        empty.apply(&PlotLayout { name: "e".into(), ..Default::default() });
        assert!(empty.shown && empty.plotted.is_empty());
        empty.apply(&layout);
        assert_eq!(empty.layout("p"), layout);
        assert_eq!(empty.name.as_deref(), Some("p"));
    }

    #[test]
    fn long_names_keep_their_end() {
        assert_eq!(name_tail("@speed", 6), "@speed");
        assert_eq!(name_tail("@nav_speed_rear", 8), "…ed_rear");
        assert_eq!(name_tail("@żółw_ćma", 4), "…ćma");
    }

    #[test]
    fn durations_and_cursor_names() {
        assert_eq!(duration(0.000_250, true), "250.0 µs");
        assert_eq!(duration(0.0123, true), "12.300 ms");
        assert_eq!(duration(-3.2, true), "-3.200 s");
        assert_eq!(duration(3725.5, true), "1h 2m 5.500s");
        assert_eq!(duration(12.0, false), "12 lines");
        assert_eq!(duration(1.0, false), "1 line");
        assert_eq!((cursor_name(0), cursor_name(25), cursor_name(26)), ("A".into(), "Z".into(), "C27".into()));
        // In placing order; Δ between neighbours in time.
        assert_eq!(
            cursor_summary(&[10.0, 4.0, 12.5], &[], false),
            "A line 11   B line 5   C line 14   Δ B→A 6 lines   Δ A→C 3 lines"
        );
        // Bookmarks are cursors too.
        let m = BookmarkCursor { line: 7, name: "B1".into(), note: "boot".into(), x: 7.0, annotation: false };
        assert_eq!(cursor_summary(&[10.0], &[m], false), "A line 11   🔖B1 line 8   Δ 🔖B1→A 3 lines");
    }

    #[test]
    fn lanes_move_by_name() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let lanes = names(&["a", "b", "c", "d"]);
        // `x` is plotted but has no lane yet: it stays where it is.
        let mut plotted = names(&["a", "x", "b", "c", "d"]);
        move_lane(&mut plotted, &lanes, 0, 2);
        assert_eq!(plotted, names(&["x", "b", "c", "a", "d"]), "down: after the target");
        move_lane(&mut plotted, &lanes, 3, 1);
        assert_eq!(plotted, names(&["x", "d", "b", "c", "a"]), "up: before the target");
        // Dropped on a lane: the lane under the pointer, scrolled or not.
        assert_eq!(lane_at(10.0, 0.0, 50.0, 0.0, 4), 0);
        assert_eq!(lane_at(10.0, 0.0, 50.0, 60.0, 4), 1);
        assert_eq!(lane_at(999.0, 0.0, 50.0, 0.0, 4), 3);
        assert_eq!(lane_at(-5.0, 0.0, 50.0, 0.0, 4), 0);
    }

    #[test]
    fn markers_widen_a_fitted_axis() {
        let m = |value| Marker { value, label: String::new() };
        assert_eq!(with_markers((10.0, 20.0), &[]), (10.0, 20.0));
        assert_eq!(with_markers((10.0, 20.0), &[m(15.0)]), (10.0, 20.0));
        assert_eq!(with_markers((10.0, 20.0), &[m(25.0), m(-5.0)]), (-5.0, 25.0));
    }

    #[test]
    fn steps_are_round() {
        assert_eq!(nice_step(0.7, true), 1.0);
        assert_eq!(nice_step(0.0013, true), 0.002);
        assert_eq!(nice_step(40.0, true), 60.0);
        assert_eq!(nice_step(130.0, false), 200.0);
        assert_eq!(x_label(36_001.25, 0.5, true), "10:00:01.3");
        assert_eq!(x_label(20_378.0 * 86_400.0 + 36_001.0, 60.0, true), "10:00:01");
        assert_eq!(short_num(12.5000001), "12.5");
    }
}
