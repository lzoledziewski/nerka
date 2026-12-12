use super::*;

/// A field's value on every line of a pattern so far.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Val {
    One(Option<Box<[u8]>>),
    Mixed,
}

impl Val {
    /// The value, if one and some.
    pub(super) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Val::One(Some(b)) => Some(b),
            _ => None,
        }
    }

    pub(super) fn join(&mut self, other: &Val) {
        if self != other {
            *self = Val::Mixed;
        }
    }
}

// ---- Stage 1: Drain over the lines ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tok {
    /// Literal text, with [`MASK`] for masked parts.
    Lit(Box<str>),
    /// Any token (the template's messages differ there).
    Any,
}

pub(super) struct Cluster {
    pub(super) key: u64,
    pub(super) toks: Vec<Tok>,
    /// Per token; empty but for [`Tok::Any`].
    pub(super) slots: Vec<Slot>,
    pub(super) sides: Sides,
    pub(super) vals: Vec<Val>,
    /// A catch-all ([`Pattern::unsorted`]): every token [`Tok::Any`].
    pub(super) catchall: bool,
    /// The templates of the chunks merged into it (their ids: [`group()`]).
    pub(super) ids: Vec<u32>,
    /// Its context ([`context_id`]).
    pub(super) ctx: u64,
    /// Per token, with `lone-word` in raw text: a level's ([`level_token`]),
    /// header; else empty. Known when it is made, so no line pays for it.
    pub(super) levels: Vec<bool>,
}

impl Cluster {
    /// No slot in it (nor a message cut at [`MAX_TOKENS`]): its lines'
    /// masked words are its tokens, the same on each.
    pub(super) fn fixed(&self) -> bool {
        !self.catchall && self.toks.iter().all(|t| matches!(t, Tok::Lit(l) if !l.contains(REST)))
    }
}

/// `n` into `c`: its lines, values and fields; the tokens they differ in
/// become slots.
pub(super) fn merge_into(c: &mut Cluster, mut n: Cluster) {
    for i in 0..c.toks.len() {
        if c.toks[i] == n.toks[i] && c.toks[i] != Tok::Any {
            continue;
        }
        if let Tok::Lit(l) = &c.toks[i] {
            let mut s = Slot::default();
            s.add(l, &c.sides);
            c.slots[i] = s;
            c.toks[i] = Tok::Any;
        }
        match &n.toks[i] {
            Tok::Lit(l) => c.slots[i].add(l, &n.sides),
            Tok::Any => c.slots[i].join(std::mem::take(&mut n.slots[i])),
        }
    }
    add_sides(&mut c.sides, &n.sides);
    for (v, w) in c.vals.iter_mut().zip(&n.vals) {
        v.join(w);
    }
    c.ids.append(&mut n.ids);
}

/// Templates of some lines: clusters, found by the fields' values, token
/// count and first literal token (`key`); at most `cap`, and
/// [`MAX_GROUP`] per group, then catch-alls by token count.
pub(super) struct Drain {
    pub(super) groups: HashMap<u64, Group>,
    pub(super) clusters: Vec<Cluster>,
    pub(super) fields: usize,
    pub(super) cap: usize,
    /// Token count → its catch-all in `clusters`.
    pub(super) catchall: HashMap<usize, usize>,
    /// Per context: its header and footer tokens ([`Sample`]; a few: a
    /// list is quicker than a set); a context not in it yet is still being
    /// sampled.
    pub(super) boiler: HashMap<u64, Vec<Box<str>>>,
    /// The text grouped holds its level (raw text, not a field such as
    /// DLT's payload): `lone-word` takes level words for header.
    pub(super) levels: bool,
}

/// The templates of one group (`key`).
#[derive(Default)]
pub(super) struct Group {
    pub(super) clusters: Vec<usize>,
    /// Per token: the one every line of the group has there (`None`: they
    /// differ, or there is none yet). Once the group holds two templates,
    /// such a token is a header or footer the messages share (`LOG:`,
    /// `Elapsed[us]:`), no sign of the same message: [`similarity`] passes
    /// it over.
    pub(super) shared: Vec<Option<Box<str>>>,
    /// Messages or templates noted.
    pub(super) seen: usize,
    /// The most templates the group held apart in one chunk (noted before
    /// the chunks' are merged: [`Drain::prenote`]). The same template from
    /// two chunks is one message, not two.
    pub(super) templates: usize,
}

impl Group {
    /// Note a message (or template: `None` where it has a wildcard).
    pub(super) fn note<'a>(&mut self, toks: impl ExactSizeIterator<Item = Option<&'a str>>) {
        if self.seen == 0 {
            self.shared = toks.map(|t| t.map(Into::into)).collect();
        } else {
            for (s, t) in self.shared.iter_mut().zip(toks) {
                if s.as_deref() != t {
                    *s = None;
                }
            }
        }
        self.seen += 1;
    }

    /// The tokens to pass over: once it holds two templates.
    pub(super) fn boilerplate(&self) -> Option<&[Option<Box<str>>]> {
        (self.clusters.len().max(self.templates) >= 2).then_some(&self.shared[..])
    }
}

/// The group of a message of tokens `toks` in context `ctx`
/// ([`context_id`]).
pub(super) fn key<'a>(toks: impl ExactSizeIterator<Item = &'a str>, ctx: u64) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    ctx.hash(&mut h);
    toks.len().hash(&mut h);
    toks.into_iter().find(|&t| !is_mask(t)).hash(&mut h);
    h.finish()
}

/// How alike template `a` and the message or template `b` (`None`: any)
/// are: the share of equal tokens where neither is a value (1 if there are
/// none). A wildcard is a difference, as in Drain, also on both sides (two
/// templates join no more readily than their lines would): else a template
/// with a few would take any message of its length that shares the rest,
/// which may be only a header and footer (`LOG: <*> <*> <*> Elapsed[us]:
/// <*>; #<*>`). Stage 2 joins what this keeps apart where it should.
///
/// Two words differing at once make it 0, as [`accept`] keeps two new
/// slots apart: `Received disconnect: Bye Bye [preauth]` and `…:
/// disconnected by user` are two messages, not `{Bye|disconnected}
/// {Bye|by} {[preauth]|user}` (LogHub 2k: grouping accuracy 0.715 →
/// 0.738, `examples/loghub_bench.rs`).
///
/// `shared`: the group's header and footer ([`Group::shared`]), `boiler`:
/// whether each token of `b` is the context's ([`Sample`]), and `levels`:
/// whether each of `a` is a level ([`Cluster::levels`]), passed over where
/// both have them.
///
/// `local`: the context's settings and rules: `new-wildcards` (not 1) words
/// may differ at once; a token holding a `keep` or `apart` word never
/// becomes or joins a wildcard (stage 2 joins what `apart` allows); a
/// template has `max-slots` wildcards at most. Where a rule refuses, 0.
pub(super) fn similarity<'a>(
    a: &[Tok],
    levels: &[bool],
    b: impl Iterator<Item = Option<&'a str>>,
    shared: Option<&[Option<Box<str>>]>,
    boiler: &[bool],
    local: &Local,
) -> f32 {
    // `new`: words that would become wildcards (neither side is one yet).
    let (mut same, mut n, mut new) = (0u32, 0u32, 0u32);
    // With rules: the wildcards it would have.
    let strict = !local.guard.is_empty() || local.max_slots.is_some();
    let mut anys = 0usize;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if strict {
            let differs = match (x, y) {
                (Tok::Any, _) => true,
                (Tok::Lit(x), Some(y)) => **x != *y,
                (Tok::Lit(_), None) => true,
            };
            if differs {
                anys += 1;
                let lit = match x {
                    Tok::Lit(x) => local.guards(x),
                    Tok::Any => false,
                };
                if lit || y.is_some_and(|y| local.guards(y)) {
                    return 0.0;
                }
            }
        }
        if let (Some(s), Some(y)) = (shared.and_then(|s| s.get(i)).and_then(Option::as_deref), y)
            && s == y
        {
            continue;
        }
        if let (Tok::Lit(x), Some(y)) = (x, y)
            && (boiler.get(i) == Some(&true) || levels.get(i) == Some(&true))
            && **x == *y
        {
            continue;
        }
        match (x, y) {
            (Tok::Lit(x), _) if is_value(x) => {}
            (_, Some(y)) if is_value(y) => {}
            (Tok::Lit(x), Some(y)) => {
                n += 1;
                if **x == *y {
                    same += 1;
                } else {
                    new += 1;
                }
            }
            _ => n += 1,
        }
    }
    if new > local.s.new_wildcards || local.max_slots.is_some_and(|m| anys > m) {
        return 0.0;
    }
    if n == 0 { 1.0 } else { same as f32 / n as f32 }
}

/// A token of masked values and ASCII punctuation only (`<*>`, `<*>;`,
/// `#<*>`). On bytes: it runs for each token of each comparison.
/// A masked value's token: a mask, or a run of bytes.
pub(super) fn is_mask(t: &str) -> bool {
    t == MASK_STR || t == BYTES_STR
}

pub(super) fn is_value(t: &str) -> bool {
    let (b, m, n) = (t.as_bytes(), MASK_STR.as_bytes(), BYTES_STR.as_bytes());
    let (mut i, mut masked) = (0, false);
    while i < b.len() {
        if b[i..].starts_with(m) || b[i..].starts_with(n) {
            masked = true;
            i += m.len();
        } else if b[i].is_ascii_punctuation() {
            i += 1;
        } else {
            return false;
        }
    }
    masked
}

impl Drain {
    pub(super) fn new(fields: usize, cap: usize) -> Self {
        Self {
            groups: HashMap::new(),
            clusters: Vec::new(),
            fields,
            cap,
            catchall: HashMap::new(),
            boiler: HashMap::new(),
            levels: false,
        }
    }

    /// No room for another template in group `key`.
    pub(super) fn full(&self, key: u64) -> bool {
        self.clusters.len() - self.catchall.len() >= self.cap
            || self.groups.get(&key).is_some_and(|g| g.clusters.len() >= MAX_GROUP)
    }

    /// `n` into the catch-all of its token count.
    pub(super) fn catch_all(&mut self, mut n: Cluster) {
        match self.catchall.get(&n.toks.len()) {
            Some(&ci) => merge_into(&mut self.clusters[ci], n),
            None => {
                for i in 0..n.toks.len() {
                    if let Tok::Lit(l) = &n.toks[i] {
                        let mut s = Slot::default();
                        s.add(l, &n.sides);
                        n.slots[i] = s;
                        n.toks[i] = Tok::Any;
                    }
                }
                n.catchall = true;
                self.catchall.insert(n.toks.len(), self.clusters.len());
                self.clusters.push(n);
            }
        }
    }

    /// The most alike template in group `key` with `len` tokens (`score`:
    /// how alike), if `sim` alike at least.
    pub(super) fn best(
        &self,
        key: u64,
        len: usize,
        sim: f32,
        score: impl Fn(&Cluster, Option<&[Option<Box<str>>]>) -> f32,
    ) -> Option<usize> {
        let mut best = None;
        let g = self.groups.get(&key)?;
        let shared = g.boilerplate().filter(|s| s.len() == len);
        for &ci in &g.clusters {
            let c = &self.clusters[ci];
            if c.toks.len() != len {
                continue;
            }
            let s = score(c, shared);
            if s >= sim && best.is_none_or(|(_, bs)| s > bs) {
                best = Some((ci, s));
            }
        }
        best.map(|(ci, _)| ci)
    }

    /// Add a message of context `ctx` ([`context_id`] of `vals`, its
    /// settings and rules `local`); returns the template (its index) it went
    /// to.
    pub(super) fn add_line(
        &mut self,
        toks: &[Cow<str>],
        side: usize,
        line: LineNo,
        vals: &[Option<Cow<[u8]>>],
        ctx: u64,
        local: &Local,
    ) -> usize {
        let here = one(side, line);
        debug_assert_eq!(vals.len(), self.fields);
        let k = key(toks.iter().map(|t| &**t), ctx);
        let bp: Vec<bool> = match self.boiler.get(&ctx) {
            Some(b) if !b.is_empty() => toks.iter().map(|t| b.iter().any(|w| **w == **t)).collect(),
            _ => Vec::new(),
        };
        let found = self.best(k, toks.len(), local.s.similarity, |c, s| {
            similarity(&c.toks, &c.levels, toks.iter().map(|t| Some(&**t)), s, &bp, local)
        });
        if let Some(g) = self.groups.get_mut(&k) {
            g.note(toks.iter().map(|t| Some(&**t)));
        }
        match found {
            Some(ci) => {
                let c = &mut self.clusters[ci];
                for (i, y) in toks.iter().enumerate() {
                    match &c.toks[i] {
                        Tok::Lit(l) if **l == **y => {}
                        Tok::Lit(l) => {
                            // The lines so far all had `l` there.
                            let mut s = Slot::default();
                            s.add(l, &c.sides);
                            s.add(y, &here);
                            c.slots[i] = s;
                            c.toks[i] = Tok::Any;
                        }
                        Tok::Any => c.slots[i].add(y, &here),
                    }
                }
                add_sides(&mut c.sides, &here);
                for (v, n) in c.vals.iter_mut().zip(vals) {
                    if !matches!(v, Val::One(o) if o.as_deref() == n.as_deref()) {
                        *v = Val::Mixed;
                    }
                }
                ci
            }
            None => {
                let n = Cluster {
                    key: k,
                    toks: toks.iter().map(|t| Tok::Lit(t.as_ref().into())).collect(),
                    slots: vec![Slot::default(); toks.len()],
                    sides: here,
                    vals: vals.iter().map(|v| Val::One(v.as_deref().map(Into::into))).collect(),
                    catchall: false,
                    ids: Vec::new(),
                    ctx,
                    levels: if self.levels && local.s.lone_word {
                        toks.iter().enumerate().map(|(i, t)| level_token(t, i, local)).collect()
                    } else {
                        Vec::new()
                    },
                };
                if self.full(k) {
                    self.catch_all(n);
                    self.catchall[&toks.len()]
                } else {
                    let g = self.groups.entry(k).or_default();
                    if g.seen == 0 {
                        g.note(toks.iter().map(|t| Some(&**t)));
                    }
                    g.clusters.push(self.clusters.len());
                    self.clusters.push(n);
                    self.clusters.len() - 1
                }
            }
        }
    }

    /// Merge a template found among other lines (its context's settings
    /// and rules: `local`).
    pub(super) fn add_cluster(&mut self, n: Cluster, local: &Local) {
        fn lit(t: &Tok) -> Option<&str> {
            match t {
                Tok::Lit(l) => Some(&**l),
                Tok::Any => None,
            }
        }
        if n.catchall {
            return self.catch_all(n);
        }
        let bp: Vec<bool> = match self.boiler.get(&n.ctx) {
            Some(b) if !b.is_empty() => {
                n.toks.iter().map(|t| lit(t).is_some_and(|t| b.iter().any(|w| **w == *t))).collect()
            }
            _ => Vec::new(),
        };
        match self.best(n.key, n.toks.len(), local.s.similarity, |c, s| {
            similarity(&c.toks, &c.levels, n.toks.iter().map(lit), s, &bp, local)
        }) {
            Some(ci) => merge_into(&mut self.clusters[ci], n),
            None if self.full(n.key) => self.catch_all(n),
            None => {
                self.groups.entry(n.key).or_default().clusters.push(self.clusters.len());
                self.clusters.push(n);
            }
        }
    }

    /// Note a template before [`Drain::add_cluster`] merges them all, so
    /// each group knows its header and footer from the start; `apart`: the
    /// templates its chunk's group held.
    pub(super) fn prenote(&mut self, n: &Cluster, apart: usize) {
        if n.catchall {
            return;
        }
        let g = self.groups.entry(n.key).or_default();
        g.note(n.toks.iter().map(|t| match t {
            Tok::Lit(l) => Some(&**l),
            Tok::Any => None,
        }));
        g.templates = g.templates.max(apart);
    }
}

// ---- Stage 2: templates merged by alignment ----
