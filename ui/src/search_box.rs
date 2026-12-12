use crate::*;

/// The Search box: looks only inside the filter result (the whole file
/// when no filter is applied) and colours hits per query.
#[derive(Default)]
pub(crate) struct SearchBox {
    pub(crate) mode: Mode,
    /// The mode last picked in the box's list: the one remembered for new
    /// tabs (`Tab::picked_mode`).
    pub(crate) picked: Mode,
    pub(crate) pattern: String,
    pub(crate) regex: bool,
    pub(crate) ignore_case: bool,
    /// The queries the box holds (from 🔍 Search / Add to search), while
    /// its text is unchanged: each is searched and coloured on its own.
    pub(crate) terms: Vec<Term>,
    /// The search the session runs (names, colours, highlighters). It
    /// runs again when the filter result changes.
    pub(crate) active: Option<Arc<ActiveSearch>>,
    /// The same for the hits the session holds.
    pub(crate) shown: Option<Arc<ActiveSearch>>,
    /// ↑ / ↓ in the box.
    pub(crate) recall: recall::Recall,
    pub(crate) preview: PreviewCache,
}

/// A search ready to run: its queries, names, colours and highlighters.
pub(crate) struct ActiveSearch {
    pub(crate) set: SearchSet,
    pub(crate) names: Vec<String>,
    pub(crate) colors: Vec<Color32>,
    pub(crate) highlighters: Vec<Highlighter>,
}

impl SearchBox {
    /// History tag for the box: `auto`, `text`, `regex` or `query`.
    pub(crate) fn tag(&self) -> &'static str {
        match self.mode {
            Mode::Auto => "auto",
            Mode::Text if self.regex => "regex",
            Mode::Text => "text",
            Mode::Query => "query",
        }
    }

    /// Fill the box from a history tag and pattern; unknown tags are ignored.
    pub(crate) fn set(&mut self, tag: &str, pattern: &str) {
        match tag {
            "text" | "regex" => {
                self.mode = Mode::Text;
                self.regex = tag == "regex";
            }
            "query" => self.mode = Mode::Query,
            "auto" => self.mode = Mode::Auto,
            _ => return,
        }
        self.pattern = pattern.to_owned();
    }

    /// The box's options as matcher options (Regex unticked = literal).
    pub(crate) fn options(&self) -> MatcherOptions {
        MatcherOptions { fixed_string: !self.regex, case_insensitive: self.ignore_case, invert: false }
    }

    /// The box's text for `terms`: OR'ed (AND binds tighter, and each term
    /// is a parenthesized chain, a string, a regex or `NOT` one of them).
    pub(crate) fn text_of(terms: &[Term]) -> String {
        terms.iter().map(|t| t.nfd.as_str()).collect::<Vec<_>>().join(" OR ")
    }

    /// The terms, if the box still holds their text.
    pub(crate) fn current_terms(&self) -> Option<&[Term]> {
        (!self.terms.is_empty() && Self::text_of(&self.terms) == self.pattern).then_some(self.terms.as_slice())
    }

    /// What the box holds as one term: typed text becomes the query that
    /// finds the same lines.
    pub(crate) fn typed_term(&self) -> Option<Term> {
        let text = self.pattern.trim();
        if text.is_empty() {
            return None;
        }
        let nfd = match self.mode {
            Mode::Text => text_to_nfd(text, &self.options()),
            Mode::Query => format!("({text})"),
            // Field names don't matter here: the term is compiled later.
            Mode::Auto => match read_auto_with(text, &self.options(), &[]) {
                AutoRead::Query { nfd, .. } => format!("({nfd})"),
                AutoRead::Text(t) | AutoRead::NotQuery { text: t, .. } => text_to_nfd(&t, &self.options()),
            },
        };
        let name: String = text.chars().take(24).collect();
        Some(Term { name, nfd, color: library::palette(0) })
    }
}
