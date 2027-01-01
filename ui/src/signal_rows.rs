//! Signals shown in the main view and the search results (owner): each line
//! that carries one of the signals picked in either one's right-click menu
//! (**Show signals**) has a row above it with their values, and what they
//! were before a change.
//! What a line received comes from the events already collected
//! (`SignalSeries::received`); no line is read for it.

use crate::line_window::LineSignal;
use eframe::egui::{self, Color32, FontId, RichText, TextFormat, text::LayoutJob};
use nerka_core::{LineNo, SignalDef, SignalSeries};
use std::sync::Arc;

/// Characters of a value shown and copied at most: a capture can be a
/// whole message.
const MAX_VALUE_CHARS: usize = 200;

/// What the view shows of the tab's signals.
#[derive(Default)]
pub struct SignalRows {
    /// The signals picked, in that order, whose events are collected.
    pub rows: Vec<(Arc<SignalDef>, Arc<SignalSeries>)>,
    /// What the menu lists, while it is open.
    pub menu: Option<SignalMenu>,
}

/// The menu's list: the signals on the line it was opened on.
pub struct SignalMenu {
    pub signals: Vec<LineSignal>,
    /// The names picked, on this line or not.
    pub shown: Vec<String>,
}

/// A choice made in the menu.
#[derive(Debug, Clone, PartialEq)]
pub enum ShowSignals {
    /// Show this one, or not any more.
    Toggle(String),
    /// Show these too.
    All(Vec<String>),
    None,
}

/// A signal's value on a line.
#[derive(Debug, PartialEq)]
struct Value {
    /// `@speed = 42`.
    text: String,
    /// ` (was 40)`, after a change.
    was: String,
    changed: bool,
}

/// `text` on one line, cut at [`MAX_VALUE_CHARS`].
fn one_line(text: &str) -> String {
    let mut s: String = text.chars().take(MAX_VALUE_CHARS).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.chars().nth(MAX_VALUE_CHARS).is_some() {
        s.push('…');
    }
    s
}

impl SignalRows {
    /// Whether `line` has a row: it carries a signal shown.
    pub fn has(&self, line: LineNo) -> bool {
        self.rows.iter().any(|(_, s)| s.event(line).is_some())
    }

    fn values(&self, line: LineNo) -> Vec<Value> {
        self.rows
            .iter()
            .filter_map(|(d, s)| {
                let r = s.received(line)?;
                let was = r.before.filter(|b| *b != r.value).map(|b| format!(" (was {})", one_line(&d.format(b))));
                Some(Value {
                    text: format!("@{} = {}", d.name(), one_line(&d.format(r.value))),
                    was: was.unwrap_or_default(),
                    changed: r.changed,
                })
            })
            .collect()
    }

    /// The row's text, as it is copied: `@speed = 42 (was 40) · @gear = D`.
    pub fn text(&self, line: LineNo) -> Option<String> {
        let values: Vec<String> = self.values(line).into_iter().map(|v| v.text + &v.was).collect();
        (!values.is_empty()).then(|| values.join(" · "))
    }

    /// The row as the view draws it: a value that changed what was held is
    /// coloured, as in the line window.
    pub fn job(&self, line: LineNo, font: &FontId, text: Color32, dim: Color32, changed: Color32) -> LayoutJob {
        let format = |color| TextFormat { font_id: font.clone(), color, ..Default::default() };
        let mut job = LayoutJob::default();
        job.append("📈 ", 0.0, format(dim));
        for (i, v) in self.values(line).iter().enumerate() {
            if i > 0 {
                job.append(" · ", 0.0, format(dim));
            }
            job.append(&v.text, 0.0, format(if v.changed { changed } else { text }));
            job.append(&v.was, 0.0, format(dim));
        }
        job
    }
}

impl SignalMenu {
    /// The **Show signals** submenu: the line's signals with their values,
    /// to tick, then those shown that it doesn't carry. It stays open for
    /// several ticks.
    pub fn show(&self, ui: &mut egui::Ui, line: LineNo) -> Option<ShowSignals> {
        let mut out = None;
        // `@time` and `@line` are on every line: nothing to show.
        let here: Vec<&LineSignal> =
            self.signals.iter().filter(|s| s.from == Some(line) && s.origin != "built in").collect();
        let away: Vec<&String> = self.shown.iter().filter(|n| !here.iter().any(|s| s.name == **n)).collect();
        let pending = self.signals.iter().filter(|s| s.from.is_none() && s.value.is_some()).count();
        let mut tick = |ui: &mut egui::Ui, name: &str, label: String| {
            let mut on = self.shown.iter().any(|n| n == name);
            if ui.checkbox(&mut on, RichText::new(label).monospace()).changed() {
                out = Some(ShowSignals::Toggle(name.to_owned()));
            }
        };
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            if here.is_empty() {
                ui.weak("This line carries no signal's value (📈 Signals defines them).");
            }
            let width = here.iter().map(|s| s.name.chars().count()).max().unwrap_or(0);
            for s in &here {
                let short = |v: &str| {
                    let v = one_line(v);
                    if v.chars().count() > 40 { v.chars().take(39).chain(['…']).collect() } else { v }
                };
                let value = short(s.value.as_deref().unwrap_or("—"));
                let was = match &s.before {
                    Some(b) if s.changed(line) => format!("  (was {})", short(b)),
                    _ => String::new(),
                };
                tick(ui, &s.name, format!("@{:<width$}  {value}{was}", s.name));
            }
            if pending > 0 {
                ui.weak(format!("{pending} more still being collected…"));
            }
            if !away.is_empty() {
                ui.separator();
                ui.weak("Shown, not on this line");
                for name in away {
                    tick(ui, name, format!("@{name}"));
                }
            }
        });
        ui.separator();
        let missing: Vec<String> =
            here.iter().filter(|s| !self.shown.contains(&s.name)).map(|s| s.name.clone()).collect();
        if ui.add_enabled(!missing.is_empty(), egui::Button::new("Show all of this line")).clicked() {
            out = Some(ShowSignals::All(missing));
        }
        if ui.add_enabled(!self.shown.is_empty(), egui::Button::new("Show none")).clicked() {
            out = Some(ShowSignals::None);
        }
        out
    }
}
