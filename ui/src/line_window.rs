use crate::*;

/// One line shown whole: its cells as the source formats them (a DLT
/// payload keeps its own line breaks), read when the window opened.
pub(crate) struct LineDetail {
    pub(crate) line: LineNo,
    pub(crate) cells: Vec<String>,
    /// Column names of a table source; empty for plain text.
    pub(crate) names: Vec<String>,
    /// The line's `level`, then every field the source supplies for it:
    /// name, value (`None`: the line has none), kind. Shown with the Fields
    /// checkbox.
    pub(crate) fields: Vec<(String, Option<String>, &'static str)>,
    pub(crate) wrap: bool,
    /// The tab's signals on this line (filled by the tab every frame:
    /// values appear once their events are collected).
    pub(crate) signals: Vec<LineSignal>,
    /// The line paired with it: a request's answer, an answer's request
    /// ([`LogSource::paired`]).
    pub(crate) paired: Option<LineNo>,
    /// A line the window asks to go to (an event that set a state, the
    /// paired line).
    pub(crate) goto: Option<LineNo>,
    /// ↑ / ↓ pressed over the window: step to the next (true) or previous
    /// line of the view it follows.
    pub(crate) step: Option<bool>,
    /// It follows the search hits (opened or moved there), else the main view.
    pub(crate) in_hits: bool,
}

/// One signal in the line window: its value on the line, and whether the
/// line itself carries it (an event) or it holds from an earlier one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LineSignal {
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    /// Where it comes from: built in, saved, query, FIBEX.
    pub(crate) origin: &'static str,
    /// The value, or none (no event yet, or still collecting).
    pub(crate) value: Option<String>,
    /// The line of the event that set the value; this line for an event.
    pub(crate) from: Option<LineNo>,
    /// An event: the value held before this line (`None`: its first, or a
    /// signal without a state before, as the line's own fields).
    pub(crate) before: Option<String>,
    /// Seconds into its state and until it ends (`@x.elapsed`,
    /// `@x.remaining`), for lifecycles and enum states.
    pub(crate) elapsed: Option<f64>,
    pub(crate) remaining: Option<f64>,
    /// A lifecycle: its state is a run of the device.
    pub(crate) lifecycle: bool,
}

impl LineSignal {
    /// How long the line is into its state and before it ends, as the
    /// window says it: a lifecycle's from its start and to its last line.
    pub(crate) fn timing_text(&self) -> String {
        let s = |x: f64| format!("{x:.2} s");
        match (self.elapsed, self.remaining, self.lifecycle) {
            (Some(e), Some(r), true) => format!("+{} from its start · {} to its end", s(e), s(r)),
            (Some(e), None, true) => format!("+{} from its start", s(e)),
            (Some(e), Some(r), false) => format!("for {} · {} more", s(e), s(r)),
            (Some(e), None, false) => format!("for {}", s(e)),
            (None, Some(r), _) => format!("{} more", s(r)),
            (None, None, _) => String::new(),
        }
    }

    /// An event whose value differs from the one held before it (its first
    /// event too: nothing was held).
    pub(crate) fn changed(&self, line: LineNo) -> bool {
        self.from == Some(line) && self.before.as_ref() != self.value.as_ref()
    }
}

/// The line window's Signals section: the signals the line carries (its
/// events); the others' state on it, with the line that set it, folded
/// away below. Returns a line to go to (one of those was clicked).
pub(crate) fn signals_section(ui: &mut egui::Ui, line: LineNo, signals: &[LineSignal]) -> Option<LineNo> {
    let (events, held): (Vec<&LineSignal>, Vec<&LineSignal>) =
        signals.iter().filter(|s| s.from.is_some()).partition(|s| s.from == Some(line));
    let pending = signals.iter().filter(|s| s.from.is_none() && s.value.is_some()).count();
    let mut goto = None;
    egui::CollapsingHeader::new(RichText::new(format!("Signals on this line ({})", events.len())).strong())
        .id_salt("line-detail-signals")
        .default_open(true)
        .show(ui, |ui| {
            if events.is_empty() {
                ui.weak("None: this line carries no signal's value.");
            }
            // A value that changed what was held is coloured, with what it
            // was (owner, 2026-11-25); the same value again stays plain.
            let changed_color = ui.visuals().warn_fg_color;
            egui::Grid::new("line-detail-signals-grid").num_columns(5).spacing([12.0, 2.0]).striped(true).show(
                ui,
                |ui| {
                    for s in &events {
                        ui.label(RichText::new(format!("@{}", s.name)).monospace().strong());
                        let value = s.value.as_deref().unwrap_or("—");
                        if s.changed(line) {
                            ui.label(RichText::new(value).monospace().strong().color(changed_color))
                                .on_hover_text("Changed on this line");
                            match &s.before {
                                Some(b) => ui.weak(format!("was {b}")),
                                None => ui.weak("first value"),
                            };
                        } else {
                            ui.monospace(value);
                            ui.weak("");
                        }
                        timing_label(ui, s);
                        ui.weak(format!("{} · {}", s.kind, s.origin));
                        ui.end_row();
                    }
                },
            );
            if pending > 0 {
                ui.weak(format!("{pending} more still being collected…"));
            }
            if held.is_empty() {
                return;
            }
            egui::CollapsingHeader::new(format!("Held from earlier lines ({})", held.len()))
                .id_salt("line-detail-held")
                .default_open(false)
                .show(ui, |ui| {
                    egui::Grid::new("line-detail-held-grid").num_columns(5).spacing([12.0, 2.0]).striped(true).show(
                        ui,
                        |ui| {
                            for s in &held {
                                ui.monospace(format!("@{}", s.name));
                                ui.monospace(s.value.as_deref().unwrap_or("—"));
                                let from = s.from.expect("held");
                                let r = ui.link(format!("↑ line {}", from + 1));
                                if r.on_hover_text("The state: set by the event on that line. Click to go there.")
                                    .clicked()
                                {
                                    goto = Some(from);
                                }
                                timing_label(ui, s);
                                ui.weak(format!("{} · {}", s.kind, s.origin));
                                ui.end_row();
                            }
                        },
                    );
                });
        });
    goto
}

/// A signal's time in its state, with the query that finds it on hover.
fn timing_label(ui: &mut egui::Ui, s: &LineSignal) {
    let text = s.timing_text();
    if text.is_empty() {
        ui.label("");
        return;
    }
    let what = if s.lifecycle {
        "since its start, and until its last line"
    } else {
        "since the value last changed, and until it changes"
    };
    ui.weak(text).on_hover_text(format!(
        "Seconds {what}: @{0}.elapsed and @{0}.remaining in queries (@{0}.elapsed <= 12s)",
        s.name
    ));
}

/// Every field `file` supplies for `line`: name, value as text (`None`
/// if the line has none), kind. Numbers show in hex too where that's how
/// they're written (SOME/IP ids).
pub(crate) fn field_values(file: &dyn LogSource, line: LineNo) -> Vec<(String, Option<String>, &'static str)> {
    // `level` first: every format has it, as the source supplies it or as
    // read from the line (a DLT `level` column shows the same).
    let level = nerka_core::Event::from_source(file, line).level();
    let level = ("level".to_string(), level.map(|l| l.as_str().to_string()), "level");
    std::iter::once(level)
        .chain(file.schema().iter().enumerate().map(|(id, def)| {
            let value = file.field(line, id).map(|v| match v {
                nerka_core::FieldValue::Str(b) => String::from_utf8_lossy(&b).into_owned(),
                nerka_core::FieldValue::U64(n) if n > 9 => format!("{n} (0x{n:x})"),
                nerka_core::FieldValue::U64(n) => n.to_string(),
                nerka_core::FieldValue::F64(x) => x.to_string(),
            });
            let kind = match def.kind {
                nerka_core::FieldKind::Str => "text",
                nerka_core::FieldKind::Name => "name",
                nerka_core::FieldKind::U64 => "number",
                nerka_core::FieldKind::F64 => "number",
            };
            (def.name.to_string(), value, kind)
        }))
        .collect()
}

/// The line window's Fields section: every field, its value and kind; a
/// field the line has no value for is dimmed.
pub(crate) fn fields_section(ui: &mut egui::Ui, fields: &[(String, Option<String>, &'static str)]) {
    egui::CollapsingHeader::new(RichText::new(format!("Fields ({})", fields.len())).strong())
        .id_salt("line-detail-fields")
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("line-detail-fields-grid").num_columns(3).spacing([12.0, 2.0]).striped(true).show(
                ui,
                |ui| {
                    for (name, value, kind) in fields {
                        match value {
                            Some(v) => {
                                ui.label(RichText::new(name).monospace().strong());
                                // Long values (a payload) are cut: the message below has all of it.
                                let shown: String = v.chars().take(200).collect();
                                ui.monospace(if v.chars().count() > 200 { format!("{shown}…") } else { shown });
                            }
                            None => {
                                ui.label(RichText::new(name).monospace().weak());
                                ui.weak("—");
                            }
                        }
                        ui.weak(*kind);
                        ui.end_row();
                    }
                },
            );
        });
}

/// Text shown in the line window at most; Copy still copies all of it.
pub(crate) const DETAIL_MAX_BYTES: usize = 1 << 20;

impl LineDetail {
    pub(crate) fn of(file: &dyn LogSource, line: LineNo) -> Option<Self> {
        let cells = file.line_detail(line)?;
        let names = file.columns().iter().map(|c| c.name.to_string()).collect();
        let fields = field_values(file, line);
        Some(LineDetail {
            line,
            cells,
            names,
            fields,
            wrap: true,
            signals: Vec::new(),
            paired: file.paired(line),
            goto: None,
            step: None,
            in_hits: false,
        })
    }

    /// The same window on another line, keeping Wrap and the view it follows.
    pub(crate) fn moved(&self, file: &dyn LogSource, line: LineNo) -> Option<Self> {
        Self::of(file, line).map(|d| LineDetail { wrap: self.wrap, in_hits: self.in_hits, ..d })
    }

    /// The window: the cells before the message as a name / value grid,
    /// the message in a selectable box with its own line breaks. Returns
    /// whether it is still open and the text to copy, if asked.
    pub(crate) fn show(&mut self, ctx: &egui::Context) -> (bool, Option<String>) {
        let mut open = true;
        let mut copied = None;
        let table = !self.names.is_empty();
        egui::Window::new(format!("Line {}", self.line + 1))
            .id(egui::Id::unique("line-detail"))
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_size([640.0, 360.0])
            .show(ctx, |ui| {
                // ↑ / ↓ over the window, or with a widget in it focused, step
                // through the log, not through the window's widgets (egui
                // moves focus with arrows). Taken before the widgets see them.
                let layer = ui.layer_id();
                let here = ctx.pointer_hover_pos().is_some_and(|p| ctx.layer_id_at(p) == Some(layer))
                    || ctx
                        .memory(|m| m.focused())
                        .and_then(|id| ctx.read_response(id))
                        .is_some_and(|r| r.layer_id == layer);
                if here {
                    let none = egui::Modifiers::NONE;
                    let (up, down) = ctx.input_mut(|i| {
                        (i.consume_key(none, egui::Key::ArrowUp), i.consume_key(none, egui::Key::ArrowDown))
                    });
                    if up || down {
                        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                        self.step = Some(down);
                    }
                }
                let msg = self.cells.last().map_or("", String::as_str);
                ui.horizontal(|ui| {
                    if table {
                        let tip = format!(
                            "The {} column, with its own line breaks",
                            self.names.last().map_or("", String::as_str)
                        );
                        if ui.button("Copy message").on_hover_text(tip).clicked() {
                            copied = Some(msg.to_owned());
                        }
                        if ui.button("Copy line").on_hover_text("Every column, tab-separated").clicked() {
                            copied = Some(self.cells.join("	"));
                        }
                    } else if ui.button("Copy").clicked() {
                        copied = Some(msg.to_owned());
                    }
                    ui.checkbox(&mut self.wrap, "Wrap");
                    if !self.fields.is_empty() {
                        let id = egui::Id::unique("line-detail-all-fields");
                        let mut all = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                        let tip = "Every field of the line (what queries can use), not only the columns";
                        if ui.checkbox(&mut all, format!("Fields ({})", self.fields.len())).on_hover_text(tip).changed()
                        {
                            ctx.data_mut(|d| d.insert_temp(id, all));
                        }
                    }
                    if let Some(p) = self.paired {
                        // A request's answer is after it, an answer's request before.
                        let (text, tip) = if p > self.line {
                            (
                                format!("↓ its answer, line {}", p + 1),
                                "The last answer to this request. Click to go there.",
                            )
                        } else {
                            (format!("↑ its request, line {}", p + 1), "The request this answers. Click to go there.")
                        };
                        if ui.link(text).on_hover_text(tip).clicked() {
                            self.goto = Some(p);
                        }
                    }
                    let lines = msg.lines().count().max(1);
                    let s = if lines == 1 { "" } else { "s" };
                    ui.weak(format!("{} characters, {lines} line{s}", msg.chars().count()));
                });
                // Everything below the buttons scrolls: many columns or
                // signals pushed the message out of a window that couldn't.
                let scroll = if self.wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
                scroll.id_salt("line-detail-scroll").auto_shrink([false, false]).show(ui, |ui| {
                    if table {
                        egui::Grid::new("line-detail-cells").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                            for (name, value) in self.names.iter().zip(&self.cells[..self.cells.len() - 1]) {
                                ui.label(RichText::new(name.as_str()).strong());
                                ui.monospace(value);
                                ui.end_row();
                            }
                        });
                    }
                    if ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("line-detail-all-fields"))).unwrap_or(false) {
                        fields_section(ui, &self.fields);
                    }
                    if !self.signals.is_empty() {
                        self.goto = signals_section(ui, self.line, &self.signals).or(self.goto);
                    }
                    ui.separator();
                    let mut shown = msg;
                    if shown.len() > DETAIL_MAX_BYTES {
                        let mut end = DETAIL_MAX_BYTES;
                        while !shown.is_char_boundary(end) {
                            end -= 1;
                        }
                        shown = &shown[..end];
                        ui.weak(format!("Showing the first {} KiB; Copy copies all of it.", DETAIL_MAX_BYTES >> 10));
                    }
                    {
                        // A `&str` buffer: selectable and copyable, not editable.
                        let mut text = shown;
                        // A text box never gets wider than the space it is in, so
                        // without Wrap the layout ignores that width and the box
                        // takes the text's own width (the scroll area scrolls it).
                        let wrap = self.wrap;
                        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                            let font = egui::TextStyle::Monospace.resolve(ui.style());
                            let width = if wrap { wrap_width } else { f32::INFINITY };
                            let job = egui::text::LayoutJob::simple(
                                buf.as_str().to_owned(),
                                font,
                                ui.visuals().text_color(),
                                width,
                            );
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                        let edit = egui::TextEdit::multiline(&mut text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .clip_text(false)
                            .layouter(&mut layouter);
                        ui.add(edit);
                    }
                });
            });
        (open, copied)
    }
}
