use crate::*;

/// One picked query under a box: how it joins the others, its name chip
/// and colour, its NFD, (filter queries) the key of its selection node
/// with whether its lines are coloured, and (search queries) whether a
/// click removes it from the box.
pub(crate) struct ChipLine<'a> {
    pub(crate) joiner: &'static str,
    pub(crate) name: &'a str,
    pub(crate) color: Color32,
    pub(crate) nfd: &'a str,
    pub(crate) origin: Cow<'a, str>,
    pub(crate) lit: Option<(u64, bool)>,
    pub(crate) removable: bool,
}

/// A click on a chip: switch a filter node's line colour, or remove the
/// `i`-th query from the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChipClick {
    Lit(u64),
    Remove(usize),
}

/// The picked queries under a box. Folded (the default): one row of name
/// chips, the NFD on hover. Unfolded (▸ / ▾): one line per query with its
/// NFD. A chip with `lit` switches its line colour (filled when on); a
/// removable one shows ✖ while hovered and a click removes it. Returns
/// what was clicked.
pub(crate) fn chips_view(ui: &mut egui::Ui, lines: &[ChipLine<'_>], open: &mut bool) -> Option<ChipClick> {
    const MAX_LINES: usize = 8;
    let mut clicked = None;
    let mut chip = |ui: &mut egui::Ui, i: usize, l: &ChipLine<'_>, folded: bool| {
        let tip = |extra: &str| {
            let nfd = if folded { format!("\n{}", l.nfd) } else { String::new() };
            format!("{}{nfd}{extra}", l.origin)
        };
        match l.lit {
            Some((key, on)) => {
                let what = if on { "\nLines coloured: click to stop" } else { "\nClick to colour its lines" };
                let r = library::chip(ui, l.name, l.color, on).interact(egui::Sense::click());
                if r.on_hover_text(tip(what)).clicked() {
                    clicked = Some(ChipClick::Lit(key));
                }
            }
            None if l.removable => {
                let r = library::removable_chip(ui, l.name, l.color);
                if r.on_hover_text(tip("\nClick to remove it from the search")).clicked() {
                    clicked = Some(ChipClick::Remove(i));
                }
            }
            None => {
                library::chip(ui, l.name, l.color, false).on_hover_text(tip(""));
            }
        }
    };
    let fold = |ui: &mut egui::Ui, open: &mut bool| {
        let (icon, tip) = if *open { ("▾", "Show the names only") } else { ("▸", "Show each query's text") };
        if ui.add(egui::Button::new(RichText::new(icon).small()).frame(false)).on_hover_text(tip).clicked() {
            *open = !*open;
        }
    };
    if !*open {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            fold(ui, open);
            for (i, l) in lines.iter().enumerate() {
                if !l.joiner.is_empty() {
                    ui.label(RichText::new(l.joiner).small().weak());
                }
                chip(ui, i, l, true);
            }
        });
        return clicked;
    }
    for (i, l) in lines.iter().enumerate().take(MAX_LINES) {
        ui.horizontal(|ui| {
            if i == 0 {
                fold(ui, open);
            }
            let w = if i == 0 { 38.0 } else { 52.0 };
            ui.add_sized([w, 14.0], egui::Label::new(RichText::new(l.joiner).small().weak()));
            chip(ui, i, l, false);
            ui.add(egui::Label::new(RichText::new(l.nfd).monospace().small()).truncate());
        });
    }
    if lines.len() > MAX_LINES {
        ui.weak(format!("… {} more (the full text is in the box above)", lines.len() - MAX_LINES));
    }
    clicked
}

/// The chip lines of a Filter box expansion; `lit` says whether a node's
/// lines are coloured (included queries only).
pub(crate) fn expansion_lines<'a>(a: &'a Applied, lit: &dyn Fn(u64) -> bool) -> Vec<ChipLine<'a>> {
    let mut includes = 0;
    a.exp
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let joiner = match p.role {
                Role::Include if includes == 0 => "",
                Role::Include => "OR",
                Role::Require => "AND",
                Role::Exclude => "AND NOT",
                // Not in the box: signals and colours only.
                Role::Signal => "signals:",
            };
            if p.role == Role::Include {
                includes += 1;
            }
            let mut origin: Cow<'_, str> = if p.query.starts_with("_sel.") {
                "local query (not in a pack)".into()
            } else {
                p.query.as_str().into()
            };
            // Issue #2: picked with an ancestor, it adds nothing to the box.
            if let Some(by) = &p.covered {
                let by = a
                    .exp
                    .parts
                    .iter()
                    .position(|q| q.query == *by && q.role == p.role)
                    .map_or(by.as_str(), |j| &a.names[j]);
                origin = format!(
                    "{origin}
In '{by}', which is picked too: not repeated in the box"
                )
                .into();
            }
            ChipLine {
                joiner,
                name: &a.names[i],
                color: a.colors[i],
                nfd: a.exp.part_nfd(p),
                origin,
                lit: (p.role != Role::Exclude).then(|| (a.keys[i], lit(a.keys[i]))),
                removable: false,
            }
        })
        .collect()
}

/// The chip lines of the Search box's queries (OR'ed).
pub(crate) fn term_lines(terms: &[Term]) -> Vec<ChipLine<'_>> {
    terms
        .iter()
        .enumerate()
        .map(|(i, t)| ChipLine {
            joiner: if i == 0 { "" } else { "OR" },
            name: &t.name,
            color: t.color,
            nfd: &t.nfd,
            origin: "search query".into(),
            lit: None,
            removable: true,
        })
        .collect()
}
