use crate::*;

/// What the Settings window changed.
#[derive(Default)]
pub(crate) struct SettingsChange {
    /// The unpack cache's limit, changed to a valid number of GiB.
    pub(crate) limit_gib: Option<u64>,
    /// Empty the unpack cache.
    pub(crate) clear: bool,
    /// Local time or UTC, or how MF4 local times are read, changed.
    pub(crate) times: bool,
    /// Export… or Import… of a settings bundle clicked.
    pub(crate) export: bool,
    pub(crate) import: bool,
    /// Reload configuration clicked.
    pub(crate) reload: bool,
    /// The theme changed.
    pub(crate) theme: bool,
    /// Profiles… clicked.
    pub(crate) profiles: bool,
}

/// What the Settings window shows: this window's name, the unpack cache
/// (`limit` as typed, in GiB) and the time settings (protocols:
/// [`protocols::settings_section`]).
pub(crate) struct SettingsFields<'a> {
    pub(crate) name: &'a mut String,
    pub(crate) theme: &'a mut egui::ThemePreference,
    pub(crate) limit: &'a mut String,
    pub(crate) local_time: &'a mut bool,
    pub(crate) mf4_local_time: &'a mut bool,
    pub(crate) ai_command: &'a mut String,
    /// An agent's answers: lines by default, at most, patterns by default.
    pub(crate) ai_limits: [&'a mut u64; 3],
}

/// The Settings window's fields ([`SettingsFields`]).
pub(crate) fn settings_ui(ui: &mut egui::Ui, f: SettingsFields<'_>) -> SettingsChange {
    let SettingsFields { name, theme, limit, local_time, mf4_local_time, ai_command, ai_limits } = f;
    let mut save = SettingsChange::default();
    egui::Grid::new("settings-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label(RichText::new("Look").strong());
        ui.end_row();
        ui.label("Theme");
        ui.horizontal(|ui| {
            let mut changed = false;
            for (t, label) in [
                (egui::ThemePreference::System, "System"),
                (egui::ThemePreference::Light, "Light"),
                (egui::ThemePreference::Dark, "Dark"),
            ] {
                changed |= ui.radio_value(theme, t, label).changed();
            }
            save.theme = changed;
        })
        .response
        .on_hover_text("System: as the desktop says; where it doesn't say (many Linux desktops), dark");
        ui.end_row();
        ui.label(RichText::new("Times").strong());
        ui.end_row();
        ui.label("Show");
        ui.horizontal(|ui| {
            let a = ui.radio_value(local_time, true, "Local time").on_hover_text(
                "This computer's time zone, with the daylight saving time of each date (as DLT Viewer and \
                 Wireshark show times). Times typed in queries without a zone are local too.",
            );
            let b = ui.radio_value(local_time, false, "UTC");
            save.times |= a.changed() || b.changed();
        });
        ui.end_row();
        ui.label("MF4");
        let r = ui.checkbox(mf4_local_time, "Start time marked as local time: read in this zone").on_hover_text(
            "An MF4 file can say its start time is the recorder's local time, without saying the zone. \
             On: read it in this computer's zone. Off: read it as UTC.",
        );
        save.times |= r.changed();
        ui.end_row();
        ui.label(RichText::new("AI agents").strong());
        ui.end_row();
        ui.label("AI command");
        ui.horizontal(|ui| {
            // A client to pick (owner, 2026-11-25), or Custom: the command line
            // below is what runs, either way.
            let picked = terminal::PRESETS.iter().find(|(_, cmd)| ai_command.trim() == *cmd).map(|(name, _)| *name);
            egui::ComboBox::from_id_salt("ai-command").selected_text(picked.unwrap_or("Custom")).show_ui(ui, |ui| {
                for (name, cmd) in terminal::PRESETS {
                    if ui.selectable_label(picked == Some(*name), format!("{name}  ({cmd})")).clicked() {
                        *ai_command = (*cmd).to_owned();
                        save.theme = true;
                    }
                }
                if ui.selectable_label(picked.is_none(), "Custom…").clicked() && picked.is_some() {
                    ai_command.clear();
                    save.theme = true;
                }
            });
            let r = ui
                .add(egui::TextEdit::singleline(ai_command).hint_text("command line").desired_width(160.0))
                .on_hover_text(
                    "What 🤖 AI opens a terminal with, in the active file's folder. It gets NERKA_WINDOW, so \
                     `nerka mcp` works on this window; Claude Code gets it at once, others need `nerka mcp \
                     --install codex` (or gemini) once. Flags can follow the command.",
                );
            save.theme |= r.changed();
        });
        ui.end_row();
        ui.label("Answers");
        ui.horizontal(|ui| {
            // Agents read in pages: what a page holds (owner, 2026-11-25).
            let [lines, most, top] = ai_limits;
            for (v, label, tip) in [
                (lines, "lines", "Lines an answer gives when the agent doesn't ask for a number"),
                (most, "at most", "Lines an answer gives at most, whatever the agent asks"),
                (top, "patterns", "Patterns and differences an answer gives when the agent doesn't ask for a number"),
            ] {
                save.theme |= ui.add(egui::DragValue::new(v).range(1..=100_000)).on_hover_text(tip).changed();
                ui.label(label);
            }
        });
        ui.end_row();
        ui.label(RichText::new("This window").strong());
        ui.end_row();
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(name).hint_text("e.g. OTA crash").desired_width(200.0))
            .on_hover_text("Shown first in the title, so Alt+Tab tells windows apart");
        ui.end_row();
        ui.label(RichText::new("Compressed MF4").strong()).on_hover_text(
            "Compressed data is unpacked once into the unpack cache and read from there, as fast as an \
             uncompressed file. Opening the file again uses it.",
        );
        ui.end_row();
        ui.label("Unpack cache");
        match nerka_core::cache_dir() {
            Some(dir) => {
                let (files, bytes) = nerka_core::input::capture::cache_usage(&dir);
                ui.horizontal(|ui| {
                    ui.label(format!("{files} file{}, {}", if files == 1 { "" } else { "s" }, size_text(bytes)))
                        .on_hover_text(dir.display().to_string());
                    let r = ui.add_enabled(files > 0, egui::Button::new("Clear"));
                    save.clear = r.on_hover_text("Remove the unpacked files (those open in a tab stay)").clicked();
                });
            }
            None => {
                ui.weak("No cache folder: unpacked into memory");
            }
        }
        ui.end_row();
        ui.label("Size limit");
        ui.horizontal(|ui| {
            let r = ui
                .add(egui::TextEdit::singleline(limit).desired_width(48.0))
                .on_hover_text("The least recently used unpacked files are removed when the cache grows past this");
            ui.label("GiB");
            match prefs::parse_gib(limit) {
                Some(n) if r.changed() => save.limit_gib = Some(n),
                Some(_) => {}
                None => {
                    ui.colored_label(ui.visuals().error_fg_color, "1–1024");
                }
            }
        });
        ui.end_row();
        ui.label(RichText::new("Text files").strong());
        ui.end_row();
        ui.label("Profiles");
        save.profiles = ui
            .button("Profiles…")
            .on_hover_text(
                "How text files are read: which lines are a record, where a line's time is (so it can be merged by time with DLT files and captures), signals switched on for them",
            )
            .clicked();
        ui.end_row();
        ui.label(RichText::new("Settings bundle").strong()).on_hover_text(
            "Packs, presets, plots, checks, signals and profiles as one .nerka-bundle file: to share them or move them \
             to another computer",
        );
        ui.end_row();
        ui.label("");
        ui.horizontal(|ui| {
            save.export = ui.button("Export…").on_hover_text("Pick what to put into a bundle, then save it").clicked();
            save.import = ui
                .button("Import…")
                .on_hover_text("Open a bundle and see what it would change before anything is written")
                .clicked();
        });
        ui.end_row();
        ui.label(RichText::new("Configuration").strong());
        save.reload = ui
            .button("Reload configuration")
            .on_hover_text(
                "Read packs, presets, plots, checks, signals, profiles and settings again, as another nerka window or an \
                 editor left them (a bar says so when this window gets the focus back). Open tabs keep how \
                 their files were read",
            )
            .clicked();
        ui.end_row();
    });
    save
}
