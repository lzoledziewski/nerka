use super::*;

/// A template in atoms, and its lines.
pub(super) struct Family {
    pub(super) parts: Vec<Part>,
    /// The words of its wordiest template, by weight ([`weigh`]): merging
    /// keeps only the words in common, but how alike another is counts
    /// against these (else each merge would make the next easier).
    pub(super) size: f32,
    pub(super) sides: Sides,
    pub(super) vals: Vec<Val>,
    pub(super) unsorted: bool,
    /// Kept apart from a pattern by [`Verdict::Apart`] in the last pass.
    pub(super) apart: bool,
    /// The pass of stage 2 that last merged another into it (0: none).
    pub(super) grew: usize,
    /// The stage-1 templates it holds.
    pub(super) ids: Vec<u32>,
    /// Its context (the fields' values): an index into [`weigh`]'s.
    pub(super) ctx: usize,
    /// Its context's id ([`context_id`]), as its stage-1 template's.
    pub(super) key: u64,
}

/// Words most lines of a context carry.
pub(super) type Boiler = std::collections::HashSet<Box<str>>;

/// A context's word weights ([`weigh`]): words not in it weigh 1.
pub(super) type Weights = HashMap<Box<str>, f32>;

/// Per context (the fields' values, `apid`, `ctid`: all one in a text
/// file), how much each word tells its messages apart: 1 − the share of the
/// context's lines that carry it, for the words stage 1 saw different
/// messages share in one place (`shared`: [`Group::shared`]); others weigh
/// one. A header or footer on every line (`LOG`, `Elapsed`, `us`) weighs
/// about 0, so [`accept`] doesn't take it for a sign of one message. A word
/// every line has but no two messages were seen to share is the message
/// itself (`gear=D`, `gear=P`) and keeps its weight; so do all words of a
/// context with one template. Sets [`Family::ctx`] and [`Family::size`];
/// returns each context's weights and fields' values, by [`Family::ctx`].
pub(super) fn weigh(families: &mut [Family], shared: &HashMap<Vec<Val>, Boiler>) -> (Vec<Weights>, Vec<Vec<Val>>) {
    let none = Boiler::default();
    let mut ctxs: HashMap<Vec<Val>, usize> = HashMap::new();
    // Per context: lines, templates, lines per word.
    let mut stats: Vec<(u64, usize, HashMap<Box<str>, u64>)> = Vec::new();
    for f in families.iter_mut() {
        let next = ctxs.len();
        f.ctx = *ctxs.entry(f.vals.clone()).or_insert(next);
        if f.ctx == stats.len() {
            stats.push(Default::default());
        }
        let (lines, n, words) = &mut stats[f.ctx];
        let count = total(&f.sides);
        *lines += count;
        *n += 1;
        let mut mine: Vec<&str> = f.words().collect();
        mine.sort_unstable();
        mine.dedup();
        for w in mine {
            *words.entry(w.into()).or_default() += count;
        }
    }
    let mut by_ctx: Vec<Option<&Vec<Val>>> = vec![None; ctxs.len()];
    for (vals, &k) in &ctxs {
        by_ctx[k] = Some(vals);
    }
    let weights: Vec<Weights> = stats
        .into_iter()
        .zip(by_ctx)
        .map(|((lines, n, words), vals)| {
            let seen = vals.and_then(|v| shared.get(v)).unwrap_or(&none);
            if n < 2 || seen.is_empty() || lines == 0 {
                return Weights::default();
            }
            words
                .into_iter()
                .filter(|(w, _)| seen.contains(w))
                .map(|(w, c)| (w, 1.0 - c as f32 / lines as f32))
                .collect()
        })
        .collect();
    for f in families.iter_mut() {
        let w = &weights[f.ctx];
        f.size = f.words().map(|x| w.get(x).copied().unwrap_or(1.0)).sum();
    }
    let mut vals: Vec<Vec<Val>> = vec![Vec::new(); ctxs.len()];
    for (v, k) in ctxs {
        vals[k] = v;
    }
    (weights, vals)
}

impl From<Cluster> for Family {
    fn from(c: Cluster) -> Self {
        let mut parts = Vec::new();
        for (t, slot) in c.toks.into_iter().zip(c.slots) {
            match t {
                Tok::Any => parts.push(Part { sep: Sep::Space, atom: Atom::Slot(slot) }),
                Tok::Lit(l) => {
                    for (k, (sep, a)) in atomize(&l).into_iter().enumerate() {
                        let sep = if k == 0 { Sep::Space } else { sep };
                        parts.push(Part { sep, atom: Atom::Lit(a.into()) });
                    }
                }
            }
        }
        let size = parts.iter().filter(|p| matches!(&p.atom, Atom::Lit(l) if is_word(l))).count() as f32;
        Family {
            parts,
            size,
            sides: c.sides,
            vals: c.vals,
            unsorted: c.catchall,
            apart: false,
            grew: 0,
            ids: c.ids,
            ctx: 0,
            key: c.ctx,
        }
    }
}

impl Family {
    pub(super) fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.parts.iter().filter_map(|p| match &p.atom {
            Atom::Slot(s) => Some(s),
            Atom::Lit(_) => None,
        })
    }

    pub(super) fn words(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|p| match &p.atom {
            Atom::Lit(l) if is_word(l) => Some(&**l),
            _ => None,
        })
    }

    /// Its masked values match any text (`value` rules in its context).
    pub(super) fn loose(&self, locals: &[Local]) -> bool {
        !locals[self.ctx].values.is_empty()
    }

    /// No field tells the two apart (both have one value, and not the same).
    pub(super) fn compatible(&self, other: &Family) -> bool {
        self.vals.iter().zip(&other.vals).all(|(a, b)| match (a, b) {
            (Val::One(Some(x)), Val::One(Some(y))) => x == y,
            _ => true,
        })
    }
}

/// How much atoms `a` and `b` have in common when aligned: a word 2, another
/// character or masked value 1, two slots 1, else nothing.
pub(super) fn weight(a: &Part, b: &Part) -> u32 {
    match (&a.atom, &b.atom) {
        (Atom::Lit(x), Atom::Lit(y)) if x == y => {
            if is_word(x) {
                2
            } else {
                1
            }
        }
        (Atom::Slot(_), Atom::Slot(_)) => 1,
        _ => 0,
    }
}

/// Aligned atoms: index in one template, in the other.
pub(super) type Pairs = Vec<(usize, usize)>;

/// The pairs of aligned atoms of the heaviest common subsequence.
pub(super) fn align(a: &[Part], b: &[Part]) -> Pairs {
    let (n, m) = (a.len(), b.len());
    let at = |i: usize, j: usize| i * (m + 1) + j;
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let mut v = dp[at(i + 1, j)].max(dp[at(i, j + 1)]);
            let w = weight(&a[i], &b[j]);
            if w > 0 {
                v = v.max(w + dp[at(i + 1, j + 1)]);
            }
            dp[at(i, j)] = v;
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < n && j < m {
        let w = weight(&a[i], &b[j]);
        if w > 0 && dp[at(i, j)] == w + dp[at(i + 1, j + 1)] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if dp[at(i + 1, j)] >= dp[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// Whether templates `a` and `b`, aligned as `pairs`, are one pattern, and
/// how alike they are (the share of words in common, of the wordier one;
/// words counted by their `weights` in the context, as [`Family::size`]:
/// [`weigh`]). They share half a word at least, at each
/// place they differ one side has one token at most (a state's value is a
/// word: `{D|P}`, `{engaged at <*> C|released}`, not two phrases) and the
/// other `side` (4; tokens: words, values and slots, so neither
/// nothing nor `<*> <*> <*>` makes room for a whole phrase), and:
/// - they differ in one place (one slot): the words in common are half the
///   words of the one with fewer at least, and a third of the other's;
/// - in several: the words in common are 60 % of either's at least.
///
/// A slot at most is new (a place where neither side is a slot yet;
/// `new-slots`): two at once vary together as far as anyone can tell,
/// `{warning|status} the data {was|is} read` holding only `warning … was`
/// and `status … is`, which are two messages. A third with one of them
/// (`warning … is`) shows the slots apart, and then both join.
///
/// `local`'s rules refuse a merge putting a `keep` word in a slot, two
/// words of an `apart` in one slot, or making more than `max-slots` slots.
pub(super) fn accept(a: &Family, b: &Family, pairs: &[(usize, usize)], weights: &Weights, local: &Local) -> Verdict {
    assess(a, b, pairs, weights, local, None)
}

/// [`accept`], saying in `notes` what it weighed and why (for
/// [`explain`]; none in the merge itself).
pub(super) fn assess(
    a: &Family,
    b: &Family,
    pairs: &[(usize, usize)],
    weights: &Weights,
    local: &Local,
    mut notes: Option<&mut Vec<String>>,
) -> Verdict {
    let mut say = |s: &dyn Fn() -> String| {
        if let Some(n) = notes.as_deref_mut() {
            n.push(s());
        }
    };
    let common: f32 = pairs
        .iter()
        .filter_map(|&(i, _)| match &a.parts[i].atom {
            Atom::Lit(l) if is_word(l) => Some(weights.get(l).copied().unwrap_or(1.0)),
            _ => None,
        })
        .sum();
    let (few, many) = (a.size.min(b.size), a.size.max(b.size));
    let tokens = |seg: &[Part]| {
        seg.iter()
            .filter(|p| matches!(&p.atom, Atom::Slot(_)) || matches!(&p.atom, Atom::Lit(l) if is_word(l) || is_mask(l)))
            .count()
    };
    let slot = |seg: &[Part]| matches!(seg, [Part { atom: Atom::Slot(_), .. }]);
    let kept = |seg: &[Part]| {
        seg.iter().find_map(|p| match &p.atom {
            Atom::Lit(l) if local.keep.contains(l) => Some(l.to_string()),
            _ => None,
        })
    };
    let (mut gaps, mut new, mut widest) = (0, 0, 0);
    let (mut long, mut rule) = (false, false);
    // Slots it would have: those aligned with slots, and a slot per gap.
    let mut slots = pairs.iter().filter(|&&(i, _)| matches!(a.parts[i].atom, Atom::Slot(_))).count();
    let (mut i, mut j) = (0, 0);
    for &(pi, pj) in pairs.iter().chain(std::iter::once(&(a.parts.len(), b.parts.len()))) {
        if i < pi || j < pj {
            let (sa, sb) = (&a.parts[i..pi], &b.parts[j..pj]);
            gaps += 1;
            slots += 1;
            widest = widest.max(sa.len()).max(sb.len());
            let (ta, tb) = (tokens(sa), tokens(sb));
            let fresh = !slot(sa) && !slot(sb);
            say(&|| {
                format!(
                    "they differ: “{}” / “{}” ({ta} and {tb} tokens{})",
                    shown(sa),
                    shown(sb),
                    if fresh { ", a new slot" } else { ", into a slot" }
                )
            });
            if ta.min(tb) > 1 {
                long = true;
                say(&|| "both sides hold a phrase there: a state's value is one token".into());
            } else if ta.max(tb) > local.s.side {
                long = true;
                say(&|| format!("a side of {} tokens there, more than side {}", ta.max(tb), local.s.side));
            }
            if fresh {
                new += 1;
            }
            if !local.keep.is_empty()
                && let Some(w) = kept(sa).or_else(|| kept(sb))
            {
                rule = true;
                say(&|| format!("rule keep {w}: the word would be in a slot"));
            }
            for g in &local.apart {
                let (x, y) = (items_in(sa, g), items_in(sb, g));
                if clash(x, y) {
                    rule = true;
                    let name = |bits: u64| {
                        let k = bits.trailing_zeros() as usize;
                        g.get(k).map(|item| item.concat()).unwrap_or_default()
                    };
                    say(&|| {
                        format!(
                            "rule apart: {} and {} would be in one slot",
                            name(x),
                            name(if y & !x != 0 { y & !x } else { y })
                        )
                    });
                }
            }
        }
        (i, j) = (pi + 1, pj + 1);
    }
    if let Some(m) = local.max_slots.filter(|&m| slots > m) {
        rule = true;
        say(&|| format!("rule max-slots {m}: it would have {slots} slots"));
    }
    // One atom for another (or for nothing), all else the same: a state
    // (`gear=D`, `gear=P`), however common the words around it; with
    // `lone-word`, only if a word in common tells the message (not a header
    // or footer word, nor a level): else the atom is the message's only
    // word (`INFO dlt_message_init()`, `INFO dlt_message_free()`).
    let anchored = || {
        pairs.iter().any(|&(i, _)| match &a.parts[i].atom {
            Atom::Lit(l) => is_word(l) && !header_word(l, local),
            _ => false,
        })
    };
    let flip = gaps == 1 && widest <= 1 && (!local.s.lone_word || anchored());
    if gaps == 1 && widest <= 1 && !flip {
        say(&|| "lone-word: no word in common but the header, so not a state".into());
    }
    let ok = flip
        || common >= 0.5
            && match gaps {
                0 => true,
                1 => common * 2.0 >= few && common * 3.0 >= many,
                _ => common * 5.0 >= many * 3.0,
            };
    let alike = if many > 0.0 { common / many } else { 0.0 };
    say(&|| {
        let need = match gaps {
            _ if flip => "none: one atom for another, the rest the same".to_owned(),
            0 => "half a word".to_owned(),
            1 => format!("half of {few:.1} and a third of {many:.1}"),
            _ => format!("60 % of {many:.1}"),
        };
        format!("words in common: {common:.1} (of {few:.1} and {many:.1}); needed: {need}; {gaps} place(s) differ")
    });
    if !ok {
        say(&|| "apart: too few words in common".into());
        Verdict::No
    } else if long {
        say(&|| "apart: a side too long (setting side)".into());
        Verdict::Side
    } else if rule {
        say(&|| "apart: a rule refuses".into());
        Verdict::Rule
    } else if new > local.s.new_slots {
        say(&|| format!("apart: {new} new slots at once, more than new-slots {}", local.s.new_slots));
        Verdict::Apart
    } else {
        say(&|| format!("one pattern: alike {:.0} %", alike * 100.0));
        Verdict::Join(alike)
    }
}

/// A place's atoms as text: `<*>` for values and slots, `∅` for nothing.
pub(super) fn shown(seg: &[Part]) -> String {
    let t = render(seg).replace([MASK, ANY, BYTES], "<*>").replace(EITHER, " ").replace(REST, "…");
    if t.is_empty() { "∅".into() } else { t }
}

/// Why stage 2 keeps two patterns apart, or would join them, in words: the
/// places they differ in, the words in common, and the setting or rule
/// that decides (with `config`'s settings and rules for `a`'s fields).
/// For tuning: stage 2 alone, on the patterns as they came out, every word
/// weighing 1 (the run also weighs header words less, and stage 1 may
/// have kept their lines apart before).
pub fn explain(a: &Pattern, b: &Pattern, config: &PatternConfig) -> Vec<String> {
    for (n, v) in &a.fields {
        if let Some((_, w)) = b.fields.iter().find(|(m, _)| m == n)
            && v != w
        {
            return vec![format!("apart: their {n} differs ({v} / {w}); patterns never join across fields")];
        }
    }
    if a.prefix.as_ref().map(|p| p.rule) != b.prefix.as_ref().map(|p| p.rule) {
        return vec!["apart: their lines' prefixes differ (prefix rules); cut and uncut lines never join".into()];
    }
    let family = |p: &Pattern| Family {
        parts: p.parts.clone(),
        size: p.parts.iter().filter(|x| matches!(&x.atom, Atom::Lit(l) if is_word(l))).count() as f32,
        sides: p.sides,
        vals: Vec::new(),
        unsorted: p.unsorted,
        apart: false,
        grew: 0,
        ids: Vec::new(),
        ctx: 0,
        key: 0,
    };
    if a.unsorted || b.unsorted {
        return vec!["apart: lines that fit no pattern (not sorted) aren't aligned".into()];
    }
    let (fa, fb) = (family(a), family(b));
    let names: Vec<String> = a.fields.iter().map(|(n, _)| n.clone()).collect();
    let vals: Vec<Option<&[u8]>> = a.fields.iter().map(|(_, v)| Some(v.as_bytes())).collect();
    let local = config.local(&names, &vals);
    let mut notes = Vec::new();
    if !local.s.merge {
        notes.push("apart: merge is off here (merge off, or no-merge)".into());
        return notes;
    }
    let pairs = align(&fa.parts, &fb.parts);
    assess(&fa, &fb, &pairs, &Weights::default(), &local, Some(&mut notes));
    notes
}

/// The items of an `apart` group (each its atoms) a place two templates
/// differ in holds, as bits: in its atoms, or in a slot's values.
pub(super) fn items_in(seg: &[Part], group: &[Vec<Box<str>>]) -> u64 {
    let mut found = 0u64;
    let mut look = |atoms: &[&str]| {
        for (k, item) in group.iter().enumerate().take(64) {
            if !item.is_empty() && atoms.windows(item.len()).any(|w| w.iter().zip(item).all(|(x, y)| *x == &**y)) {
                found |= 1 << k;
            }
        }
    };
    if let [Part { atom: Atom::Slot(s), .. }] = seg {
        for v in &s.values {
            let atoms = atomize(&v.text);
            look(&atoms.iter().map(|(_, a)| a.as_str()).collect::<Vec<_>>());
        }
    } else {
        let atoms: Vec<&str> = seg
            .iter()
            .filter_map(|p| match &p.atom {
                Atom::Lit(l) => Some(&**l),
                Atom::Slot(_) => None,
            })
            .collect();
        look(&atoms);
    }
    found
}

/// Two sides holding different items of an `apart` group.
pub(super) fn clash(a: u64, b: u64) -> bool {
    a != 0 && b != 0 && (a | b).count_ones() >= 2
}

/// What [`accept`] says of two templates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Verdict {
    /// One pattern; how alike they are.
    Join(f32),
    /// Alike enough, but more slots than `new-slots` would be new: apart
    /// until another pattern holds one of them as a slot.
    Apart,
    /// Alike enough, but a side is too long (`side`, or two phrases).
    Side,
    /// Alike enough, but a rule refuses (`keep`, `apart`, `max-slots`).
    Rule,
    No,
}

/// Templates kept apart in stage 2, by why ([`PatternStats`]).
#[derive(Default)]
pub(super) struct Refused {
    pub(super) apart: std::sync::atomic::AtomicUsize,
    pub(super) side: std::sync::atomic::AtomicUsize,
    pub(super) rules: std::sync::atomic::AtomicUsize,
}

/// `a` and `b` as one: the aligned atoms kept, each place they differ a slot
/// holding both sides' values.
pub(super) fn merge(a: Family, b: &Family, pairs: &[(usize, usize)]) -> Family {
    /// A side's atoms at a place where they differ, into `slot`.
    fn add(slot: &mut Slot, seg: &[Part], f: &Family) {
        if let [Part { atom: Atom::Slot(s), .. }] = seg {
            slot.join(s.clone());
            return;
        }
        let text = render(seg);
        if text.is_empty() || text.contains([' ', EITHER, ANY]) {
            slot.wide = true;
        }
        slot.add(&text, &f.sides);
    }
    let mut parts = Vec::new();
    let (mut i, mut j) = (0, 0);
    for &(pi, pj) in pairs.iter().chain(std::iter::once(&(a.parts.len(), b.parts.len()))) {
        let (sa, sb) = (&a.parts[i..pi], &b.parts[j..pj]);
        let gap = !sa.is_empty() || !sb.is_empty();
        if gap {
            let mut slot = Slot::default();
            add(&mut slot, sa, &a);
            add(&mut slot, sb, b);
            let sep = match (sa.first(), sb.first()) {
                (Some(x), Some(y)) if x.sep == y.sep => x.sep,
                _ => Sep::Either,
            };
            parts.push(Part { sep, atom: Atom::Slot(slot) });
        }
        if pi < a.parts.len() {
            let (x, y) = (&a.parts[pi], &b.parts[pj]);
            // After a place where one side has nothing, either.
            let sep = if x.sep == y.sep && !(gap && (sa.is_empty() || sb.is_empty())) { x.sep } else { Sep::Either };
            let atom = match (&x.atom, &y.atom) {
                (Atom::Slot(s), Atom::Slot(t)) => {
                    let mut s = s.clone();
                    s.join(t.clone());
                    Atom::Slot(s)
                }
                (atom, _) => atom.clone(),
            };
            parts.push(Part { sep, atom });
        }
        (i, j) = (pi + 1, pj + 1);
    }
    // Each slot here holds both templates' cut of their messages, which
    // needn't be the same cut (`stretch`).
    for p in &mut parts {
        if let Atom::Slot(s) = &mut p.atom {
            s.stretch = true;
        }
    }
    let mut vals = a.vals;
    for (v, w) in vals.iter_mut().zip(&b.vals) {
        v.join(w);
    }
    let mut sides = a.sides;
    add_sides(&mut sides, &b.sides);
    let mut ids = a.ids;
    ids.extend_from_slice(&b.ids);
    Family {
        parts,
        size: a.size.max(b.size),
        sides,
        vals,
        unsorted: false,
        apart: a.apart,
        grew: a.grew,
        ids,
        ctx: a.ctx,
        key: a.key,
    }
}

/// Lines tried against another pattern's query in [`absorb`].
pub(super) const SAMPLE_LINES: usize = 24;

/// Lines of `f` to try a query on: its first and last in each set, then
/// the first of each value of its slots (up to [`SAMPLE_LINES`]).
pub(super) fn sample_lines(f: &Family) -> Vec<(usize, LineNo)> {
    let mut out: Vec<(usize, LineNo)> = Vec::new();
    let put = |side: usize, line: LineNo, out: &mut Vec<(usize, LineNo)>| {
        if out.len() < SAMPLE_LINES && !out.contains(&(side, line)) {
            out.push((side, line));
        }
    };
    for (side, t) in f.sides.iter().enumerate() {
        if t.count > 0 {
            put(side, t.first, &mut out);
            put(side, t.last, &mut out);
        }
    }
    for p in &f.parts {
        if let Atom::Slot(s) = &p.atom {
            for v in &s.values {
                for (side, t) in v.sides.iter().enumerate() {
                    if t.count > 0 {
                        put(side, t.first, &mut out);
                    }
                }
            }
        }
    }
    out
}

/// Stage 2's patterns with each one whose lines another's query takes
/// merged into it: `a` takes `b` when `a`'s regex matches every line of
/// `b`'s tried ([`sample_lines`]), their fields don't tell them apart and
/// `local`'s rules allow it (`keep`, `apart`: [`assess`]'s). Without it a
/// split message (`proxy.cse.cuhk.edu.hk:<*> open through proxy …`, `<*>
/// open through proxy …`) is two patterns where the second's query, ▾
/// Filter or 🔍 Search, shows the first's lines too.
///
/// Of those taking `b`, the one of most words joins it (the closest), the
/// most lines among equals; the most specific go first, so a chain (`b` in
/// `a`, `a` in `c`) ends in the most general. Only patterns whose words
/// `b` holds all are tried; one of no words (a catch-all) takes none; with
/// `lone-word`, nor does one of header words only (`[ <*>]~DLT~ <*>~INFO
/// <*>`, which would take every one-word message).
pub(super) fn absorb(
    mut fams: Vec<Family>,
    locals: &[Local],
    sets: &[Set],
    readings: &[Reading],
    cut: Option<&Cut>,
    progress: &Progress,
) -> Result<Vec<Family>> {
    let words = |f: &Family| {
        let mut w: Vec<Box<str>> = f.words().map(Into::into).collect();
        w.sort_unstable();
        w
    };
    let sorted: Vec<Vec<Box<str>>> = fams.iter().map(words).collect();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for w in &sorted {
        let mut d: Vec<&str> = w.iter().map(|x| &**x).collect();
        d.dedup();
        for x in d {
            *seen.entry(x).or_default() += 1;
        }
    }
    let usable = |f: &Family| !f.unsorted && locals[f.ctx].s.merge && f.parts.len() <= MAX_ATOMS;
    let telling = |f: &Family| {
        let local = &locals[f.ctx];
        !local.s.lone_word || f.words().any(|w| !header_word(w, local))
    };
    // Each pattern by its rarest word: those whose rarest word `b` holds
    // are the only ones that may take it.
    let mut by_rarest: HashMap<&str, Vec<usize>> = HashMap::new();
    for (k, w) in sorted.iter().enumerate() {
        if usable(&fams[k])
            && let Some(r) = w.iter().map(|x| &**x).min_by_key(|x| (seen[x], *x))
        {
            by_rarest.entry(r).or_default().push(k);
        }
    }
    let subset = |a: &[Box<str>], b: &[Box<str>]| {
        let mut j = 0;
        a.iter().all(|x| {
            while j < b.len() && b[j] < *x {
                j += 1;
            }
            let hit = j < b.len() && b[j] == *x;
            j += 1;
            hit
        })
    };
    let mut regexes: HashMap<usize, Option<regex::Regex>> = HashMap::new();
    let mut order: Vec<usize> = (0..fams.len()).collect();
    order.sort_by(|&x, &y| sorted[y].len().cmp(&sorted[x].len()).then(by_count(&fams[x].sides, &fams[y].sides)));
    let mut gone = vec![false; fams.len()];
    for (n, &b) in order.iter().enumerate() {
        if n % 256 == 0 && progress.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !usable(&fams[b]) {
            continue;
        }
        let mut candidates: Vec<usize> = Vec::new();
        let mut distinct: Vec<&str> = sorted[b].iter().map(|x| &**x).collect();
        distinct.dedup();
        for w in distinct {
            for &a in by_rarest.get(w).into_iter().flatten() {
                if a != b
                    && !gone[a]
                    && fams[a].compatible(&fams[b])
                    && subset(&sorted[a], &sorted[b])
                    && telling(&fams[a])
                {
                    candidates.push(a);
                }
            }
        }
        candidates
            .sort_by(|&x, &y| sorted[y].len().cmp(&sorted[x].len()).then(by_count(&fams[x].sides, &fams[y].sides)));
        let mut texts: Option<Vec<String>> = None;
        let found = candidates.into_iter().find_map(|a| {
            let re = regexes
                .entry(a)
                .or_insert_with(|| regex::Regex::new(&parts_regex(&fams[a].parts, &[], fams[a].loose(locals))).ok())
                .as_ref()?;
            let texts = texts.get_or_insert_with(|| {
                sample_lines(&fams[b])
                    .into_iter()
                    .map(|(side, line)| {
                        let text = text_of(sets[side].source, &readings[side], line);
                        match cut {
                            Some(cut) => cut.message(&fams[b].vals, text).into_owned(),
                            None => text.into_owned(),
                        }
                    })
                    .collect()
            });
            if !texts.iter().all(|t| re.is_match(t)) {
                return None;
            }
            let pairs = align(&fams[a].parts, &fams[b].parts);
            rules_allow(&fams[a], &fams[b], &pairs, &locals[fams[a].ctx]).then_some((a, pairs))
        });
        if let Some((a, pairs)) = found {
            let into = std::mem::replace(
                &mut fams[a],
                Family {
                    parts: vec![],
                    size: 0.0,
                    sides: Sides::default(),
                    vals: vec![],
                    unsorted: false,
                    apart: false,
                    grew: 0,
                    ids: vec![],
                    ctx: 0,
                    key: 0,
                },
            );
            fams[a] = merge(into, &fams[b], &pairs);
            // Its template may have grown slots: its regex again.
            regexes.remove(&a);
            gone[b] = true;
        }
    }
    let mut out: Vec<Family> = fams.into_iter().zip(gone).filter(|(_, g)| !g).map(|(f, _)| f).collect();
    out.sort_by(|a, b| by_count(&a.sides, &b.sides));
    Ok(out)
}

/// Stage 2 merges by templates, so where one side of a slot held a stage-1
/// slot beside other parts (`<*> <*> <*>` against
/// `nova.osapi_compute.wsgi.server`: one chunk of lines made a template
/// with a slot where another's kept the words), that side's values aren't
/// in any template: the slot would hold a "value" that is only where values
/// were. Those slots of the families `which` are read from their lines
/// (`lines`, per family and set) instead, by the family's regex with each
/// such slot a group; a line it misses keeps the value not known.
#[allow(clippy::too_many_arguments)]
pub(super) fn reread(
    fams: &mut [Family],
    which: &[usize],
    lines: Vec<[Vec<LineNo>; 2]>,
    once: &[(usize, Sides)],
    locals: &[Local],
    sets: &[Set],
    readings: &[Reading],
    cut: Option<&Cut>,
    progress: &Progress,
) -> Result<()> {
    // Each family's regex on a message masked as stage 1 masks it (a
    // masked value one marker, so it can't take the words beside it), its
    // slots to read each a group.
    fn masked_regex(text: &str, re: &mut String) {
        let mut buf = [0u8; 4];
        for c in text.chars() {
            match c {
                ANY => re.push_str(".*?"),
                REST => re.push_str(".*"),
                EITHER => re.push_str(r"\s*"),
                c if c.is_whitespace() => re.push_str(r"\s+"),
                c => re.push_str(&regex::escape(c.encode_utf8(&mut buf))),
            }
        }
    }
    let regexes: Vec<Option<(regex::Regex, Vec<usize>)>> = which
        .iter()
        .map(|&k| {
            let f = &fams[k];
            let mut re = String::from(r"^\s*");
            let mut groups = Vec::new();
            for (i, p) in f.parts.iter().enumerate() {
                if i > 0 {
                    re.push_str(sep_regex(p.sep));
                }
                match &p.atom {
                    Atom::Lit(l) => masked_regex(l, &mut re),
                    Atom::Slot(s) if s.to_read() => {
                        re.push_str(&format!("(?<u{}>.*?)", groups.len()));
                        groups.push(i);
                    }
                    Atom::Slot(s) if s.is_state() => {
                        re.push_str("(?:");
                        for (j, v) in s.values.iter().enumerate() {
                            if j > 0 {
                                re.push('|');
                            }
                            masked_regex(&v.text, &mut re);
                        }
                        re.push(')');
                    }
                    Atom::Slot(s) if s.wide => re.push_str(".*?"),
                    Atom::Slot(_) => re.push_str(r"\S+"),
                }
            }
            re.push_str(r"\s*$");
            regex::Regex::new(&re).ok().map(|re| (re, groups))
        })
        .collect();
    // The lines in pieces of a chunk, so one big pattern is read in
    // parallel too; a template without slots, by one of its lines, each
    // value counted on all of them (`once`: its family and lines).
    let mut tasks: Vec<(usize, usize, &[LineNo], Option<&Sides>)> = Vec::new();
    for (n, lines) in lines.iter().enumerate() {
        if regexes[n].is_some() {
            for (side, lines) in lines.iter().enumerate() {
                tasks.extend(lines.chunks(CHUNK).map(|c| (n, side, c, None)));
            }
        }
    }
    let firsts: Vec<(usize, usize, LineNo, &Sides)> = once
        .iter()
        .filter(|(n, _)| regexes[*n].is_some())
        .map(|(n, sides)| {
            let side = usize::from(sides[0].count == 0);
            (*n, side, sides[side].first, sides)
        })
        .collect();
    for (n, side, line, sides) in &firsts {
        tasks.push((*n, *side, std::slice::from_ref(line), Some(*sides)));
    }
    let unknown = ANY.to_string();
    let read: Vec<(usize, Vec<Slot>)> = tasks
        .into_par_iter()
        .map(|(n, side, lines, all)| {
            if progress.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let f = &fams[which[n]];
            let local = &locals[f.ctx];
            let (re, groups) = regexes[n].as_ref().expect("a regex");
            let masked = |t: &str| -> String { masked_words(t.split_ascii_whitespace(), local).join(" ") };
            let mut slots: Vec<Slot> = groups.iter().map(|_| Slot { wide: true, ..Default::default() }).collect();
            // A message masked gives its values masked: read each one once
            // (by the hash of its masked words).
            let key = |t: &str| -> u64 {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                masked_words(t.split_ascii_whitespace(), local).hash(&mut h);
                h.finish()
            };
            let mut seen: HashMap<u64, Vec<String>> = HashMap::new();
            for &line in lines {
                let text = text_of(sets[side].source, &readings[side], line);
                let text = match cut {
                    Some(cut) => cut.message(&f.vals, text),
                    None => text,
                };
                let values = seen.entry(key(&text)).or_insert_with(|| {
                    let text = masked(&text);
                    match re.captures(&text) {
                        Some(c) => (0..groups.len())
                            .map(|g| c.name(&format!("u{g}")).map_or("", |m| m.as_str()).to_owned())
                            .collect(),
                        None => vec![unknown.clone(); groups.len()],
                    }
                });
                let sides = all.copied().unwrap_or_else(|| one(side, line));
                for (slot, v) in slots.iter_mut().zip(values.iter()) {
                    slot.add(v, &sides);
                }
            }
            Ok((n, slots))
        })
        .collect::<Result<_>>()?;
    let mut joined: Vec<Option<Vec<Slot>>> = vec![None; which.len()];
    for (n, slots) in read {
        match &mut joined[n] {
            Some(all) => all.iter_mut().zip(slots).for_each(|(a, s)| a.join(s)),
            none => *none = Some(slots),
        }
    }
    for (n, slots) in joined.into_iter().enumerate() {
        let (Some(slots), Some((_, groups))) = (slots, &regexes[n]) else { continue };
        for (&i, mut slot) in groups.iter().zip(slots) {
            slot.values.sort_by(|a, b| by_count(&a.sides, &b.sides));
            fams[which[n]].parts[i].atom = Atom::Slot(slot);
        }
    }
    Ok(())
}

/// Whether `local`'s rules let `b` join `a` aligned as `pairs`: no `keep`
/// word into a slot, no two items of an `apart` group in one (as
/// [`assess`]).
pub(super) fn rules_allow(a: &Family, b: &Family, pairs: &[(usize, usize)], local: &Local) -> bool {
    if local.keep.is_empty() && local.apart.is_empty() {
        return true;
    }
    let (mut i, mut j) = (0, 0);
    for &(pi, pj) in pairs.iter().chain(std::iter::once(&(a.parts.len(), b.parts.len()))) {
        if i < pi || j < pj {
            let (sa, sb) = (&a.parts[i..pi], &b.parts[j..pj]);
            let kept = |seg: &[Part]| seg.iter().any(|p| matches!(&p.atom, Atom::Lit(l) if local.keep.contains(l)));
            if kept(sa) || kept(sb) || local.apart.iter().any(|g| clash(items_in(sa, g), items_in(sb, g))) {
                return false;
            }
        }
        (i, j) = (pi + 1, pj + 1);
    }
    true
}

/// How many words `f` and a template of words `sorted` hold both (with
/// repeats): at least as many as an alignment of the two can match.
pub(super) fn shared_words(f: &Family, sorted: &[&str]) -> usize {
    let mut theirs: Vec<&str> = f.words().collect();
    theirs.sort_unstable();
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < theirs.len() && j < sorted.len() {
        match theirs[i].cmp(sorted[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

/// Merge templates into patterns, most lines first: each is aligned with the
/// patterns sharing its rarer words and joins the most alike one that
/// [`accept`]s it. Catch-alls, and templates past the first [`MAX_MERGE`],
/// stay as they are.
///
/// Pass `pass` > 1 aligns only the patterns kept [`Verdict::Apart`] last
/// time, after all the others, and only with those that have grown a slot
/// since (merged in the pass before or in this one): the others they were
/// kept apart from as they are.
/// `weights` and `locals` (settings and rules) are per context
/// ([`Family::ctx`]): `no-merge` leaves a context's templates as they are;
/// `refused` counts those kept apart.
pub(super) fn merge_all(
    mut templates: Vec<Family>,
    pass: usize,
    weights: &[Weights],
    locals: &[Local],
    refused: &Refused,
    progress: &Progress,
) -> Result<Vec<Family>> {
    let later = pass > 1;
    templates.sort_by(|a, b| by_count(&a.sides, &b.sides));
    if later {
        templates.sort_by_key(|t| t.apart);
    }
    let mut out: Vec<Family> = Vec::new();
    // Word → the patterns holding it (in a later pass, those grown).
    let mut index: HashMap<Box<str>, Vec<usize>> = HashMap::new();
    let indexed = |f: &Family| !later || f.grew + 1 >= pass;
    for (n, mut t) in templates.into_iter().enumerate() {
        if n % 1024 == 0 && progress.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let align_it = locals[t.ctx].s.merge && if later { t.apart } else { n < MAX_MERGE };
        t.apart = false;
        if t.unsorted || !align_it {
            if later && indexed(&t) {
                let at = out.len();
                for w in t.words() {
                    let list = index.entry(w.into()).or_default();
                    if list.last() != Some(&at) {
                        list.push(at);
                    }
                }
            }
            out.push(t);
            continue;
        }
        let apart = AtomicBool::new(false);
        let [long, rule] = [(); 2].map(|_| AtomicBool::new(false));
        let mut mine: Vec<&str> = t.words().collect();
        mine.sort_unstable();
        let mut words = mine.clone();
        words.dedup();
        words.sort_by_key(|w| index.get(*w).map_or(0, Vec::len));
        let mut candidates: Vec<usize> = Vec::new();
        for w in &words {
            for &c in index.get(*w).into_iter().flatten() {
                if !candidates.contains(&c) {
                    candidates.push(c);
                }
            }
            if candidates.len() >= CANDIDATES {
                break;
            }
        }
        // The most alike, the first of equals (in parallel: alignments of
        // long templates add up).
        let best = (t.parts.len() <= MAX_ATOMS)
            .then(|| {
                candidates
                    .par_iter()
                    .enumerate()
                    .filter_map(|(k, &c)| {
                        let f = &out[c];
                        let local = &locals[f.ctx];
                        if f.unsorted || !local.s.merge || f.parts.len() > MAX_ATOMS || !f.compatible(&t) {
                            return None;
                        }
                        // The words aligned are some of those both hold: too
                        // few of them, and `accept` can't pass.
                        let shared = shared_words(f, &mine);
                        if shared == 0 || shared as f32 * 3.0 < f.size.max(t.size) {
                            return None;
                        }
                        let pairs = align(&f.parts, &t.parts);
                        let flag = match accept(f, &t, &pairs, &weights[f.ctx], local) {
                            Verdict::Join(s) => return Some((k, c, s, pairs)),
                            Verdict::Apart => &apart,
                            Verdict::Side => &long,
                            Verdict::Rule => &rule,
                            Verdict::No => return None,
                        };
                        flag.store(true, Ordering::Relaxed);
                        None
                    })
                    .reduce_with(|a, b| if b.2 > a.2 || (b.2 == a.2 && b.0 < a.0) { b } else { a })
                    .map(|(_, c, s, pairs)| (c, s, pairs))
            })
            .flatten();
        let words: Vec<Box<str>> = words.into_iter().map(Into::into).collect();
        let at = match best {
            Some((c, _, pairs)) => {
                let f = std::mem::replace(
                    &mut out[c],
                    Family {
                        parts: vec![],
                        size: 0.0,
                        sides: Sides::default(),
                        vals: vec![],
                        unsorted: false,
                        apart: false,
                        grew: 0,
                        ids: vec![],
                        ctx: 0,
                        key: 0,
                    },
                );
                out[c] = merge(f, &t, &pairs);
                out[c].grew = pass;
                c
            }
            None => {
                t.apart = apart.into_inner();
                for (flag, count) in
                    [(t.apart, &refused.apart), (long.into_inner(), &refused.side), (rule.into_inner(), &refused.rules)]
                {
                    if flag {
                        count.fetch_add(1, Ordering::Relaxed);
                    }
                }
                out.push(t);
                out.len() - 1
            }
        };
        if !indexed(&out[at]) {
            continue;
        }
        for w in words {
            let list = index.entry(w).or_default();
            if !list.contains(&at) {
                list.push(at);
            }
        }
    }
    Ok(out)
}

/// Each slot's values sorted, and what they all begin or end with moved
/// out of the slot: `{gear=D|gear=P}` → `gear={D|P}`.
pub(super) fn factor(parts: Vec<Part>) -> Vec<Part> {
    let mut out = Vec::with_capacity(parts.len());
    for p in parts {
        let Atom::Slot(mut slot) = p.atom else {
            out.push(p);
            continue;
        };
        slot.values.sort_by(|a, b| by_count(&a.sides, &b.sides));
        if slot.overflow || slot.values.len() < 2 || slot.values.iter().any(|v| v.text.is_empty()) {
            out.push(Part { sep: p.sep, atom: Atom::Slot(slot) });
            continue;
        }
        let atoms: Vec<Atoms> = slot.values.iter().map(|v| atomize(&v.text)).collect();
        let shortest = atoms.iter().map(Vec::len).min().unwrap_or(0);
        let same = |k: &dyn Fn(&Atoms) -> usize, with_sep: bool| {
            let (s0, t0) = &atoms[0][k(&atoms[0])];
            *t0 != ANY.to_string()
                && atoms.iter().all(|a| {
                    let (s, t) = &a[k(a)];
                    t == t0 && (!with_sep || s == s0)
                })
        };
        // Leave one atom at least in every value.
        let mut pre = 0;
        while pre + 1 < shortest && same(&|_| pre, pre > 0) {
            pre += 1;
        }
        let mut suf = 0;
        while pre + suf + 1 < shortest && same(&|a| a.len() - 1 - suf, true) {
            suf += 1;
        }
        if pre == 0 && suf == 0 {
            out.push(Part { sep: p.sep, atom: Atom::Slot(slot) });
            continue;
        }
        let first = &atoms[0];
        for (k, (s, t)) in first[..pre].iter().enumerate() {
            out.push(Part { sep: if k == 0 { p.sep } else { *s }, atom: Atom::Lit(t.as_str().into()) });
        }
        let slot_sep = if pre == 0 {
            p.sep
        } else if atoms.iter().all(|a| a[pre].0 == first[pre].0) {
            first[pre].0
        } else {
            Sep::Either
        };
        slot.wide = false;
        for (v, a) in slot.values.iter_mut().zip(&atoms) {
            let mut text = String::new();
            for (k, (s, t)) in a[pre..a.len() - suf].iter().enumerate() {
                if k > 0 {
                    match s {
                        Sep::Space => text.push(' '),
                        Sep::Tight => {}
                        Sep::Either => text.push(EITHER),
                    }
                }
                text.push_str(t);
            }
            slot.wide |= text.contains([' ', EITHER, ANY]);
            v.text = text;
        }
        out.push(Part { sep: slot_sep, atom: Atom::Slot(slot) });
        for (s, t) in &first[first.len() - suf..] {
            out.push(Part { sep: *s, atom: Atom::Lit(t.as_str().into()) });
        }
    }
    out
}

// ---- Differences between two sets ----
