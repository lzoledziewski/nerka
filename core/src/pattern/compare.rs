use super::*;

/// What changed between set A and set B: a pattern's lines, or a slot
/// value's share of its pattern's lines.
#[derive(Debug, Clone)]
pub struct Difference {
    /// Index into [`Patterns::patterns`].
    pub pattern: usize,
    /// A slot value: (slot, value) indexes into [`Pattern::slots`] and its
    /// [`Slot::values`]; `None`: the pattern itself.
    pub value: Option<(usize, usize)>,
    /// Lines in A and B.
    pub counts: [u64; 2],
    /// Out of how many lines in A and B: all lines (a pattern), the
    /// pattern's lines (a value).
    pub of: [u64; 2],
    /// How surely it changed: Dunning's log-likelihood ratio G² (one degree
    /// of freedom: 3.84 is p = 0.05, 10.8 is p = 0.001). Unlike a ratio it
    /// weighs the evidence: 0 → 1 line scores low, 0 → 500 high.
    pub score: f64,
    /// What it is, at the [`Listed::min_score`] it was listed with.
    pub change: Change,
}

impl Difference {
    /// How many times more often in B than in A, by rate (smoothed, so a
    /// side with none stays finite).
    pub fn ratio(&self) -> f64 {
        let rate = |k: usize| (self.counts[k] as f64 + 0.5) / (self.of[k] as f64 + 1.0);
        rate(1) / rate(0)
    }
}

/// G² of a 2 × 2 table: `a` of `na` against `b` of `nb`.
pub(super) fn g2(a: u64, na: u64, b: u64, nb: u64) -> f64 {
    fn xlx(x: f64) -> f64 {
        if x > 0.0 { x * x.ln() } else { 0.0 }
    }
    let (a, b, na, nb) = (a as f64, b as f64, na as f64, nb as f64);
    let (c, d) = (na - a, nb - b);
    let g = xlx(a) + xlx(b) + xlx(c) + xlx(d) - xlx(a + b) - xlx(c + d) - xlx(na) - xlx(nb) + xlx(na + nb);
    (2.0 * g).max(0.0)
}

/// What a [`Difference`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// Lines in B only.
    New,
    /// Lines in A only.
    Gone,
    /// Lines in both, more or fewer, scoring [`Listed::min_score`] at least.
    Changed,
    /// Lines in both, scoring less: the same behaviour on both sides, as
    /// far as the counts tell.
    Same,
}

impl Change {
    pub const ALL: [Change; 4] = [Change::New, Change::Gone, Change::Changed, Change::Same];

    pub fn name(self) -> &'static str {
        match self {
            Change::New => "new",
            Change::Gone => "gone",
            Change::Changed => "changed",
            Change::Same => "same",
        }
    }
}

/// The rows a compare lists: patterns, their slots' values, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rows {
    #[default]
    All,
    Patterns,
    Values,
}

impl Rows {
    pub const ALL: [Rows; 3] = [Rows::All, Rows::Patterns, Rows::Values];

    pub fn name(self) -> &'static str {
        match self {
            Rows::All => "all",
            Rows::Patterns => "patterns",
            Rows::Values => "values",
        }
    }

    pub fn parse(text: &str) -> std::result::Result<Rows, String> {
        Rows::ALL
            .into_iter()
            .find(|r| r.name().eq_ignore_ascii_case(text.trim()))
            .ok_or_else(|| format!("rows '{text}': all, patterns or values"))
    }

    pub(super) fn keeps(self, value: bool) -> bool {
        match self {
            Rows::All => true,
            Rows::Patterns => !value,
            Rows::Values => value,
        }
    }
}

/// A compare's default minimum score: G² 10.8 is p = 0.001.
pub const MIN_SCORE: f64 = 10.8;

/// What [`differences`] lists: which [`Change`]s, the score that tells a
/// change from the same, and which rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listed {
    pub min_score: f64,
    /// New, gone, changed, same: as [`Change::ALL`].
    pub changes: [bool; 4],
    pub rows: Rows,
}

impl Default for Listed {
    /// New, gone and changed, patterns and values.
    fn default() -> Self {
        Listed { min_score: MIN_SCORE, changes: [true, true, true, false], rows: Rows::All }
    }
}

impl Listed {
    pub fn shows(&self, c: Change) -> bool {
        self.changes[c as usize]
    }

    /// `new,gone,changed,same` (any of them, comma-separated), or `all`.
    pub fn parse_changes(text: &str) -> std::result::Result<[bool; 4], String> {
        let mut out = [false; 4];
        for w in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            if w.eq_ignore_ascii_case("all") {
                out = [true; 4];
                continue;
            }
            let c = Change::ALL
                .into_iter()
                .find(|c| c.name().eq_ignore_ascii_case(w))
                .ok_or_else(|| format!("'{w}': new, gone, changed, same or all"))?;
            out[c as usize] = true;
        }
        if out == [false; 4] {
            return Err("nothing to list: new, gone, changed, same or all".into());
        }
        Ok(out)
    }

    /// The changes listed, as [`Listed::parse_changes`] reads them.
    pub fn changes_text(&self) -> String {
        Change::ALL.into_iter().filter(|&c| self.shows(c)).map(Change::name).collect::<Vec<_>>().join(",")
    }
}

/// What changed between the sets of a [`compare()`]: each pattern's lines
/// against all lines, and, where a pattern has lines on both sides, each
/// value of its slots (all values kept, `!overflow`) against the pattern's
/// lines; those `listed` shows. New ones first, then gone ones (most lines
/// first, whatever their score: one line in B only is weak evidence of a
/// change in rate, but a message that never showed in A is what one looks
/// for), then changed ones scoring `min_score` at least, surest first, then
/// the same ones (lines on both sides, scoring less), most lines first.
pub fn differences(ps: &Patterns, listed: &Listed) -> Vec<Difference> {
    let mut out = Vec::new();
    let mut add = |pattern: usize, value: Option<(usize, usize)>, counts: [u64; 2], of: [u64; 2]| {
        let score = g2(counts[0], of[0], counts[1], of[1]);
        let change = match counts {
            [0, _] => Change::New,
            [_, 0] => Change::Gone,
            _ if score >= listed.min_score => Change::Changed,
            _ => Change::Same,
        };
        if listed.shows(change) && listed.rows.keeps(value.is_some()) {
            out.push(Difference { pattern, value, counts, of, score, change });
        }
    };
    for (k, p) in ps.patterns.iter().enumerate() {
        let counts = [p.sides[0].count, p.sides[1].count];
        add(k, None, counts, ps.lines);
        if counts[0] == 0 || counts[1] == 0 {
            continue;
        }
        for (s, slot) in p.slots().enumerate() {
            // A value not known may be any of the others: no counts to compare.
            if slot.overflow || slot.values.len() < 2 || slot.unread() {
                continue;
            }
            for (v, value) in slot.values.iter().enumerate() {
                add(k, Some((s, v)), [value.sides[0].count, value.sides[1].count], counts);
            }
        }
    }
    out.sort_by(|a, b| {
        let lines = |d: &Difference| d.counts[0] + d.counts[1];
        a.change
            .cmp(&b.change)
            .then_with(|| match a.change {
                Change::Changed => b.score.total_cmp(&a.score),
                _ => lines(b).cmp(&lines(a)),
            })
            .then(a.pattern.cmp(&b.pattern))
    });
    out
}
