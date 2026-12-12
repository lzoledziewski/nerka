use super::*;

/// What a set's lines are read as: the field grouped, and the context
/// fields' ids (by name, so two sources of different schemas line up).
pub(super) struct Reading {
    pub(super) field: Option<FieldId>,
    pub(super) context: Vec<Option<FieldId>>,
}

pub(super) fn group(sets: &[Set], options: &PatternOptions, progress: &Progress) -> Result<Patterns> {
    debug_assert!((1..=2).contains(&sets.len()));
    let config = &options.config;
    let field_of = |source: &dyn LogSource| -> Result<Option<FieldId>> {
        let schema = source.schema();
        Ok(match &options.field {
            Some(f) if f.eq_ignore_ascii_case("raw") => None,
            Some(f) => Some(
                schema
                    .iter()
                    .position(|d| d.name.eq_ignore_ascii_case(f))
                    .ok_or_else(|| Error::Format(format!("no field {f} in {}", source.name())))?,
            ),
            None => schema.iter().position(|d| d.name == "payload" && d.kind == FieldKind::Str),
        })
    };
    // Context: the cheap text fields of the first set, but the file: files
    // opened together are one set (their lifecycles compared across files),
    // and a configuration's rules outlive the file's name.
    let schema = sets[0].source.schema();
    let field = field_of(sets[0].source)?;
    let mut context: Vec<String> = (0..schema.len())
        .filter(|&i| {
            Some(i) != field
                && !schema[i].costly
                && (matches!(schema[i].kind, FieldKind::Str | FieldKind::Name) || schema[i].names_message)
                && schema[i].name != crate::input::concat::FILE_FIELD
        })
        .map(|i| schema[i].name.to_string())
        .collect();
    // `prefix` rules: which cut a line, and their groups, are context too.
    let prefixes = config.prefixes();
    let cut = (!prefixes.is_empty()).then(|| Cut::new(prefixes, &mut context, schema));
    let context = context;
    let readings: Vec<Reading> = sets
        .iter()
        .map(|set| {
            let schema = set.source.schema();
            Ok(Reading {
                field: field_of(set.source)?,
                context: context.iter().map(|n| schema.iter().position(|d| d.name == n.as_str())).collect(),
            })
        })
        .collect::<Result<_>>()?;
    // Levels in the text grouped (`lone-word`): raw text, not a field.
    let levels = readings.iter().all(|r| r.field.is_none());
    let mut lines = [0u64; 2];
    for (side, set) in sets.iter().enumerate() {
        lines[side] = set.lines.map_or(set.source.line_count(), |l| l.len() as u64);
    }
    progress.set_total(lines[0] + lines[1]);
    // The tasks: chunks of each set's lines, set A's first.
    let tasks: Vec<(usize, usize, usize)> = (0..sets.len())
        .flat_map(|side| {
            let n = lines[side] as usize;
            (0..n.div_ceil(CHUNK)).map(move |c| (side, c * CHUNK, ((c + 1) * CHUNK).min(n)))
        })
        .collect();
    let started = Instant::now();
    // Stage 1: per chunk its templates, the lines `ignore` rules left out,
    // and with `options.lines` each line's template (an index into them;
    // `u32::MAX`: left out).
    let parts: Vec<(Drain, Vec<u32>, u64, Rest)> = tasks
        .clone()
        .into_par_iter()
        .map(|(side, from, to)| {
            if progress.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let Set { source, lines } = sets[side];
            let reading = &readings[side];
            let mut locals = Locals::new(config, &context);
            let mut d = Drain::new(context.len(), MAX_PER_CHUNK);
            d.levels = levels;
            // Each line's template: a pattern's lines, and its slots read
            // from them (`reread`).
            let mut of_line = vec![u32::MAX; to - from];
            let mut vals = Vec::with_capacity(context.len());
            let mut ignored = 0u64;
            // Each context's first lines wait until its header and footer are
            // known (`Sample`).
            let mut samples: HashMap<u64, Sample> = HashMap::new();
            for i in from..to {
                let line = lines.map_or(i as LineNo, |l| l[i]);
                let mut text = text_of(source, reading, line);
                read_context(source, reading, line, &mut vals);
                if let Some(cut) = &cut {
                    // The source's fields choose the `prefix` rule.
                    let ctx = context_id(&vals);
                    let rule = locals.get(ctx, || vals.iter().map(|v| v.as_deref()).collect()).prefix;
                    text = cut.apply(rule, text, &mut vals);
                }
                let ctx = context_id(&vals);
                let local = locals.get(ctx, || vals.iter().map(|v| v.as_deref()).collect());
                if local.ignores(&text) {
                    ignored += 1;
                    continue;
                }
                let mut toks = masked_words(text.split_ascii_whitespace().take(MAX_TOKENS + 1), local);
                if toks.len() > MAX_TOKENS {
                    toks.truncate(MAX_TOKENS - 1);
                    toks.push(Cow::Borrowed(REST_STR));
                }
                if !d.boiler.contains_key(&ctx) {
                    let s = samples.entry(ctx).or_default();
                    s.count(&toks, local.s.header_places);
                    s.held.push((
                        i,
                        line,
                        toks.iter().map(|t| t.to_string()).collect(),
                        vals.iter().map(|v| v.as_deref().map(<[u8]>::to_vec)).collect(),
                    ));
                    if s.n >= local.s.header_sample {
                        let s = samples.remove(&ctx).expect("sampled");
                        flush(&mut d, ctx, &s, local, side, from, &mut of_line);
                    }
                    continue;
                }
                let t = d.add_line(&toks, side, line, &vals, ctx, local);
                of_line[i - from] = t as u32;
            }
            // Contexts with fewer lines here, in the order they began: pooled
            // with the other chunks' (`pool`).
            let mut rest: Vec<(u64, Sample)> = samples.into_iter().collect();
            rest.sort_by_key(|(_, s)| s.held[0].0);
            progress.add((to - from) as u64);
            Ok((d, of_line, ignored, rest))
        })
        .collect::<Result<_>>()?;
    let (mut parts, rests): (Vec<Chunk>, Vec<Rest>) = parts.into_iter().map(|(d, o, n, r)| ((d, o, n), r)).unzip();
    let pooled = pool(&mut parts, rests, &tasks, config, &context, context.len(), levels);
    // A template's id: its index in its chunk plus the templates of the
    // chunks before.
    let mut offsets = Vec::with_capacity(parts.len());
    let mut of_lines = Vec::with_capacity(parts.len());
    let mut all = Drain::new(context.len(), MAX_TEMPLATES);
    all.levels = levels;
    let mut next = 0u32;
    let mut ignored = [0u64; 2];
    for ((d, _, n), (side, _, _)) in parts.iter().zip(&tasks) {
        ignored[*side] += n;
        for (ctx, words) in &d.boiler {
            let all = all.boiler.entry(*ctx).or_default();
            for w in words {
                if !all.contains(w) {
                    all.push(w.clone());
                }
            }
        }
        for c in &d.clusters {
            all.prenote(c, d.groups.get(&c.key).map_or(1, |g| g.clusters.len()));
        }
    }
    if let Some((d, _)) = &pooled {
        for c in &d.clusters {
            all.prenote(c, d.groups.get(&c.key).map_or(1, |g| g.clusters.len()));
        }
    }
    let mut locals = Locals::new(config, &context);
    // Per template id: no slot in it, so its lines are one masked text.
    let mut fixed: Vec<bool> = Vec::new();
    for (d, of_line, _) in parts {
        offsets.push(next);
        of_lines.push(of_line);
        let n = d.clusters.len() as u32;
        for (k, mut c) in d.clusters.into_iter().enumerate() {
            c.ids = vec![next + k as u32];
            fixed.push(c.fixed());
            let local = locals.get(c.ctx, || c.vals.iter().map(Val::bytes).collect());
            all.add_cluster(c, local);
        }
        next += n;
        if progress.is_cancelled() {
            return Err(Error::Cancelled);
        }
    }
    // The pooled lines' templates, after the chunks'.
    let mut pooled_lines = Vec::new();
    if let Some((d, lines)) = pooled {
        let n = d.clusters.len() as u32;
        for (k, mut c) in d.clusters.into_iter().enumerate() {
            c.ids = vec![next + k as u32];
            fixed.push(c.fixed());
            let local = locals.get(c.ctx, || c.vals.iter().map(Val::bytes).collect());
            all.add_cluster(c, local);
        }
        pooled_lines = lines.into_iter().map(|(task, i, t)| (task, i, next + t as u32)).collect();
        next += n;
    }
    // The words stage 1 saw different messages share, per context.
    let mut shared: HashMap<Vec<Val>, Boiler> = HashMap::new();
    for g in all.groups.values() {
        let (Some(toks), Some(&first)) = (g.boilerplate(), g.clusters.first()) else { continue };
        let words = shared.entry(all.clusters[first].vals.clone()).or_default();
        for t in toks.iter().flatten() {
            for (_, a) in atomize(t) {
                if is_word(&a) {
                    words.insert(a.into());
                }
            }
        }
    }
    let mut families: Vec<Family> = all.clusters.into_iter().map(Family::from).collect();
    let templates = families.len();
    let stage1 = started.elapsed();
    let started = Instant::now();
    // Each context's settings and rules; its `header` words count as
    // shared.
    let mut by_vals: HashMap<Vec<Val>, Local> = HashMap::new();
    for f in &families {
        if by_vals.contains_key(&f.vals) {
            continue;
        }
        let vals: Vec<Option<&[u8]>> = f.vals.iter().map(Val::bytes).collect();
        let local = config.local(&context, &vals);
        if !local.header.is_empty() {
            let words = shared.entry(f.vals.clone()).or_default();
            for (_, a) in local.header.iter().flat_map(|h| atomize(h)) {
                if is_word(&a) {
                    words.insert(a.into());
                }
            }
        }
        by_vals.insert(f.vals.clone(), local);
    }
    let (mut weights, ctxs) = weigh(&mut families, &shared);
    let mut locals: Vec<Local> = ctxs.iter().map(|v| by_vals.remove(v).unwrap_or_default()).collect();
    // `lone-word`: each context's header and footer words (stage 1's, and
    // its `header` rules'); level words are header too, weighing nothing.
    if locals.iter().any(|l| l.s.lone_word) {
        let mut done = vec![false; locals.len()];
        for f in &families {
            let local = &mut locals[f.ctx];
            if !local.s.lone_word || std::mem::replace(&mut done[f.ctx], true) {
                continue;
            }
            local.levels = levels;
            let tokens = all.boiler.get(&f.key).into_iter().flatten().chain(&local.header);
            let words: Vec<Box<str>> =
                tokens.flat_map(|t| atomize(t)).filter(|(_, a)| is_word(a)).map(|(_, a)| a.into()).collect();
            local.header_words.extend(words);
        }
        for f in families.iter_mut().filter(|f| locals[f.ctx].s.lone_word && locals[f.ctx].levels) {
            let w = &mut weights[f.ctx];
            for l in f.words().filter(|l| is_level(l)) {
                w.insert(l.into(), 0.0);
            }
        }
        for f in families.iter_mut() {
            let w = &weights[f.ctx];
            f.size = f.words().map(|x| w.get(x).copied().unwrap_or(1.0)).sum();
        }
    }
    // Stage 2.
    let refused = Refused::default();
    if locals.iter().any(|l| l.s.merge) {
        families = merge_all(families, 1, &weights, &locals, &refused, progress)?;
        // A merge adds `new-slots` slots at most (`accept`), so a pattern
        // kept apart from one may join it once another has given it the
        // slot: again for those, while that joins any.
        for pass in 2..=MAX_PASSES {
            let n = families.len();
            if !families.iter().any(|f| f.apart) {
                break;
            }
            families = merge_all(families, pass, &weights, &locals, &refused, progress)?;
            if families.len() == n {
                break;
            }
        }
        // A pattern whose lines another's query takes is that one.
        families = absorb(families, &locals, sets, &readings, cut.as_ref(), progress)?;
        // Slots whose values the templates don't tell: read from the lines.
        let which: Vec<usize> = (0..families.len()).filter(|&k| families[k].slots().any(Slot::to_read)).collect();
        if !which.is_empty() {
            let mut fam_of = vec![u32::MAX; next as usize];
            for (n, &k) in which.iter().enumerate() {
                for &id in &families[k].ids {
                    fam_of[id as usize] = n as u32;
                }
            }
            let mut lines: Vec<[Vec<LineNo>; 2]> = vec![Default::default(); which.len()];
            // A template without slots: its lines counted, one read.
            let mut once: HashMap<u32, (usize, Sides)> = HashMap::new();
            let mut put = |side: usize, from: usize, i: usize, id: u32| {
                if let Some(&n) = fam_of.get(id as usize).filter(|&&n| n != u32::MAX) {
                    let line = sets[side].lines.map_or((from + i) as LineNo, |l| l[from + i]);
                    if fixed[id as usize] {
                        let (_, sides) = once.entry(id).or_insert((n as usize, Sides::default()));
                        add_sides(sides, &one(side, line));
                    } else {
                        lines[n as usize][side].push(line);
                    }
                }
            };
            for (((side, from, _), offset), of_line) in tasks.iter().zip(&offsets).zip(&of_lines) {
                for (i, &t) in of_line.iter().enumerate().filter(|(_, t)| **t != u32::MAX) {
                    put(*side, *from, i, offset + t);
                }
            }
            for &(task, i, id) in &pooled_lines {
                let (side, from, _) = tasks[task];
                put(side, from, i, id);
            }
            let once: Vec<(usize, Sides)> = once.into_values().collect();
            reread(&mut families, &which, lines, &once, &locals, sets, &readings, cut.as_ref(), progress)?;
        }
    }
    // A field goes into the queries where patterns differ in it.
    let telling: Vec<bool> = (0..context.len())
        .map(|f| {
            let mut seen: Option<&Val> = None;
            families.iter().any(|c| match (&c.vals[f], seen) {
                (Val::Mixed, _) => true,
                (v, None) => {
                    seen = Some(v);
                    false
                }
                (v, Some(s)) => v != s,
            })
        })
        .collect();
    let mut patterns: Vec<Pattern> = families
        .into_iter()
        .map(|f| {
            let local = &locals[f.ctx];
            let mut parts = f.parts;
            cap_values(&mut parts, local.s.state_values);
            let marker = cut.as_ref().map(|c| c.marker);
            Pattern {
                fields: context
                    .iter()
                    .zip(&f.vals)
                    .zip(&telling)
                    .enumerate()
                    .filter_map(|(k, ((name, v), &t))| match v {
                        Val::One(Some(b)) if t && Some(k) != marker => {
                            Some((name.clone(), String::from_utf8_lossy(b).into_owned()))
                        }
                        _ => None,
                    })
                    .collect(),
                prefix: cut.as_ref().and_then(|c| c.prefix(&f.vals, &context)),
                // A pattern's lines share their context (`proto` among it),
                // so its first line tells.
                whole_line: {
                    let side = usize::from(f.sides[0].count == 0);
                    let r = &readings[side];
                    r.field.is_some() && field_text(sets[side].source, r, f.sides[side].first).is_none()
                },
                parts: factor(parts),
                sides: f.sides,
                unsorted: f.unsorted,
                lines: Default::default(),
                ids: f.ids,
                loose: !local.values.is_empty(),
            }
        })
        .collect();
    patterns.sort_by(|a, b| by_count(&a.sides, &b.sides));
    if options.lines {
        // Template id → its pattern; each line to its template's.
        let mut pattern_of = vec![0u32; next as usize];
        for (k, p) in patterns.iter().enumerate() {
            for &id in &p.ids {
                pattern_of[id as usize] = k as u32;
            }
        }
        for (((side, from, _), offset), of_line) in tasks.iter().zip(&offsets).zip(&of_lines) {
            let set_lines = sets[*side].lines;
            for (i, &t) in of_line.iter().enumerate() {
                if t == u32::MAX {
                    continue;
                }
                let line = set_lines.map_or((from + i) as LineNo, |l| l[from + i]);
                patterns[pattern_of[(offset + t) as usize] as usize].lines[*side].push(line);
            }
        }
        if !pooled_lines.is_empty() {
            for &(task, i, id) in &pooled_lines {
                let (side, from, _) = tasks[task];
                let line = sets[side].lines.map_or((from + i) as LineNo, |l| l[from + i]);
                patterns[pattern_of[id as usize] as usize].lines[side].push(line);
            }
            for p in &mut patterns {
                p.lines.iter_mut().for_each(|l| l.sort_unstable());
            }
        }
    }
    let stats = PatternStats {
        templates,
        stage1,
        stage2: started.elapsed(),
        apart: refused.apart.load(Ordering::Relaxed),
        side: refused.side.load(Ordering::Relaxed),
        rules: refused.rules.load(Ordering::Relaxed),
        ignored,
    };
    let lines = [lines[0] - ignored[0], lines[1] - ignored[1]];
    Ok(Patterns { field: field.map(|id| schema[id].name.to_string()), patterns, lines, stats })
}

/// Each context's settings and rules ([`PatternConfig::local`]), resolved
/// once.
pub(super) struct Locals<'c> {
    pub(super) config: &'c PatternConfig,
    pub(super) names: &'c [String],
    /// Without rules: the one for all.
    pub(super) all: Option<Local>,
    pub(super) by_ctx: HashMap<u64, Local>,
}

impl<'c> Locals<'c> {
    pub(super) fn new(config: &'c PatternConfig, names: &'c [String]) -> Self {
        let all = config.rules.is_empty().then(|| config.local(names, &[]));
        Locals { config, names, all, by_ctx: HashMap::new() }
    }

    /// Context `ctx`'s, its fields' values `vals` (asked for once).
    pub(super) fn get<'v>(&mut self, ctx: u64, vals: impl FnOnce() -> Vec<Option<&'v [u8]>>) -> &Local {
        let Locals { config, names, all, by_ctx } = self;
        match all {
            Some(l) => l,
            None => by_ctx.entry(ctx).or_insert_with(|| config.local(names, &vals())),
        }
    }
}

/// A context's held lines into `d`, now its header and footer are known
/// (`local`'s `header` words among them); each line's template into
/// `of_line` (if kept: [`PatternOptions::lines`]).
pub(super) fn flush(d: &mut Drain, ctx: u64, s: &Sample, local: &Local, side: usize, from: usize, of_line: &mut [u32]) {
    let ts = flush_with(d, ctx, s, local, &[], &|_| side);
    for ((i, ..), t) in s.held.iter().zip(ts) {
        if let Some(o) = of_line.get_mut(i - from) {
            *o = t as u32;
        }
    }
}

/// [`flush`]'s work: the header and footer words (`known`: more, from
/// elsewhere) and the held lines into `d`, line `k` of set `side_of(k)`;
/// returns each held line's template.
pub(super) fn flush_with(
    d: &mut Drain,
    ctx: u64,
    s: &Sample,
    local: &Local,
    known: &[Box<str>],
    side_of: &dyn Fn(usize) -> usize,
) -> Vec<usize> {
    let mut words = s.boilerplate(local);
    words.extend(local.header.iter().cloned());
    words.extend(known.iter().cloned());
    d.boiler.insert(ctx, words.into_iter().collect());
    let mut out = Vec::with_capacity(s.held.len());
    for (k, (_, line, toks, vals)) in s.held.iter().enumerate() {
        let toks: Vec<Cow<str>> = toks.iter().map(|t| Cow::Borrowed(t.as_str())).collect();
        let vals: Vec<Option<Cow<[u8]>>> = vals.iter().map(|v| v.as_deref().map(Cow::Borrowed)).collect();
        out.push(d.add_line(&toks, side_of(k), *line, &vals, ctx, local));
    }
    out
}

/// A chunk's stage 1: its templates, each line's template (`u32::MAX`:
/// left out), the lines ignored.
pub(super) type Chunk = (Drain, Vec<u32>, u64);
/// A chunk's contexts it saw too few lines of ([`pool`]).
pub(super) type Rest = Vec<(u64, Sample)>;
/// The pooled lines' drain, and each line's (task, index in its chunk,
/// template).
pub(super) type Pooled = (Drain, Vec<(usize, usize, usize)>);

/// Lines held of a context, at most, pooled across chunks ([`pool`]); past
/// that, each chunk's rare contexts go as they would alone.
pub(super) const POOL: usize = 256 * 1024;

/// The contexts each chunk saw too few lines of to tell their header and
/// footer (`rests`, per task), pooled: their counts summed, so a context
/// with a few lines in every chunk is sampled on them all, then their
/// lines grouped in a drain of their own (with what other chunks knew of
/// the context's header). Returns that drain and each line's (task, index
/// in its chunk, template); none if there were no such lines. Past
/// [`POOL`] lines, each chunk's go into its own drain instead (rare
/// contexts everywhere: holding them all would cost too much memory).
pub(super) fn pool(
    parts: &mut [Chunk],
    rests: Vec<Rest>,
    tasks: &[(usize, usize, usize)],
    config: &PatternConfig,
    context: &[String],
    fields: usize,
    levels: bool,
) -> Option<Pooled> {
    let held: usize = rests.iter().flatten().map(|(_, s)| s.held.len()).sum();
    if held == 0 {
        return None;
    }
    let mut locals = Locals::new(config, context);
    if held > POOL {
        for ((d, of_line, _), (rest, &(side, from, _))) in parts.iter_mut().zip(rests.into_iter().zip(tasks)) {
            for (ctx, s) in rest {
                let vals = &s.held[0].3;
                let local = locals.get(ctx, || vals.iter().map(Option::as_deref).collect());
                flush(d, ctx, &s, local, side, from, of_line);
            }
        }
        return None;
    }
    // What the chunks knew of each context's header.
    let mut known: HashMap<u64, Vec<Box<str>>> = HashMap::new();
    for (d, _, _) in parts.iter() {
        for (ctx, words) in &d.boiler {
            let k = known.entry(*ctx).or_default();
            k.extend(words.iter().filter(|w| !k.contains(w)).cloned().collect::<Vec<_>>());
        }
    }
    // Per context, in the order first seen: its pooled sample, and each
    // held line's task.
    let mut order: Vec<u64> = Vec::new();
    let mut by_ctx: HashMap<u64, (Sample, Vec<usize>)> = HashMap::new();
    for (task, rest) in rests.into_iter().enumerate() {
        for (ctx, s) in rest {
            let (pooled, from) = by_ctx.entry(ctx).or_insert_with(|| {
                order.push(ctx);
                Default::default()
            });
            from.extend(std::iter::repeat_n(task, s.held.len()));
            pooled.absorb(s);
        }
    }
    let mut d = Drain::new(fields, MAX_TEMPLATES);
    d.levels = levels;
    let mut lines = Vec::with_capacity(held);
    for ctx in order {
        let (s, from) = by_ctx.remove(&ctx).expect("seen");
        let vals = &s.held[0].3;
        let local = locals.get(ctx, || vals.iter().map(Option::as_deref).collect());
        let empty = Vec::new();
        let ts = flush_with(&mut d, ctx, &s, local, known.get(&ctx).unwrap_or(&empty), &|k| tasks[from[k]].0);
        for (((i, ..), task), t) in s.held.iter().zip(&from).zip(ts) {
            lines.push((*task, i - tasks[*task].1, t));
        }
    }
    Some((d, lines))
}

/// Slots of more than `n` values (`state-values`): `<*>`, not a state;
/// those on the most lines kept.
pub(super) fn cap_values(parts: &mut [Part], n: usize) {
    for p in parts {
        if let Atom::Slot(s) = &mut p.atom
            && s.values.len() > n
        {
            s.values.sort_by(|a, b| by_count(&a.sides, &b.sides));
            s.values.truncate(n);
            s.overflow = true;
        }
    }
}

/// The grouped field's text of `line`; `None` when there is no field or
/// the line has no value for it, so its whole line is grouped instead (a
/// text log's line in a view with a DLT: every one was empty, one
/// pattern; [`Pattern::whole_line`]). The one place that decides it
/// (review 2026-11-29 R22).
pub(super) fn field_text<'s>(source: &'s dyn LogSource, reading: &Reading, line: LineNo) -> Option<Cow<'s, str>> {
    Some(match source.field(line, reading.field?)? {
        FieldValue::Str(Cow::Borrowed(b)) => String::from_utf8_lossy(b),
        FieldValue::Str(Cow::Owned(b)) => Cow::Owned(String::from_utf8_lossy(&b).into_owned()),
        _ => Cow::Borrowed(""),
    })
}

/// The text grouped of `line`: its field's, else the whole line.
pub(super) fn text_of<'s>(source: &'s dyn LogSource, reading: &Reading, line: LineNo) -> Cow<'s, str> {
    field_text(source, reading, line).unwrap_or_else(|| source.line_text(line).unwrap_or_default())
}

/// The context fields' values of `line` into `vals`.
pub(super) fn read_context<'s>(
    source: &'s dyn LogSource,
    reading: &Reading,
    line: LineNo,
    vals: &mut Vec<Option<Cow<'s, [u8]>>>,
) {
    vals.clear();
    vals.extend(reading.context.iter().map(|id| match id.and_then(|id| source.field(line, id)) {
        Some(FieldValue::Str(b)) => Some(b),
        // A number naming the message (DLT `mid`), as its digits.
        Some(FieldValue::U64(n)) => Some(Cow::Owned(n.to_string().into_bytes())),
        _ => None,
    }));
}

/// The context's hidden field naming the `prefix` rule that cut a line
/// (`0`, `1`, …; `-`: none): lines cut and not never share a pattern, and
/// [`absorb`] cuts its sample lines as stage 1 did. Not a name a scope can
/// write, and never one of a pattern's fields.
pub(super) const PREFIX_RULE: &str = "\u{1}prefix";

/// `prefix` rules at work ([`config::Action::Prefix`]): their regexes, and
/// where the rule that cut a line and each regex's named groups go among
/// the context's values (after the source's fields).
pub(super) struct Cut<'c> {
    pub(super) res: Vec<&'c regex::Regex>,
    pub(super) marker: usize,
    /// Per regex: each named group's index in its captures, its place in
    /// the context.
    pub(super) groups: Vec<Vec<(usize, usize)>>,
}

impl<'c> Cut<'c> {
    /// The marker and the groups' names added to `context`; a group named
    /// like a field of the source is left out (the field wins).
    pub(super) fn new(
        res: Vec<&'c regex::Regex>,
        context: &mut Vec<String>,
        schema: &[crate::event::FieldDef],
    ) -> Self {
        let marker = context.len();
        context.push(PREFIX_RULE.into());
        let groups = res
            .iter()
            .map(|re| {
                re.capture_names()
                    .enumerate()
                    .filter_map(|(g, name)| {
                        let name = name?;
                        if schema.iter().any(|d| d.name.eq_ignore_ascii_case(name)) {
                            return None;
                        }
                        let at = context.iter().position(|n| n == name).unwrap_or_else(|| {
                            context.push(name.to_owned());
                            context.len() - 1
                        });
                        Some((g, at))
                    })
                    .collect()
            })
            .collect();
        Cut { res, marker, groups }
    }

    /// `text` without what `rule` matches at its start, its groups and the
    /// rule into `vals` (`-` where it matches nothing, or no rule applies).
    pub(super) fn apply<'s>(
        &self,
        rule: Option<usize>,
        text: Cow<'s, str>,
        vals: &mut [Option<Cow<'s, [u8]>>],
    ) -> Cow<'s, str> {
        let found = rule.and_then(|k| Some((k, self.res[k].captures(&text)?)));
        let Some((k, caps)) = found else {
            vals[self.marker] = Some(Cow::Borrowed(b"-"));
            return text;
        };
        for &(g, at) in &self.groups[k] {
            vals[at] = caps.get(g).map(|m| Cow::Owned(m.as_str().as_bytes().to_vec()));
        }
        let end = caps.get(0).map_or(0, |m| m.end());
        drop(caps);
        vals[self.marker] = Some(Cow::Owned(k.to_string().into_bytes()));
        match text {
            Cow::Borrowed(t) => Cow::Borrowed(&t[end..]),
            Cow::Owned(t) => Cow::Owned(t[end..].to_owned()),
        }
    }

    /// The rule that cut a family's lines, from its context's values.
    pub(super) fn rule(&self, vals: &[Val]) -> Option<usize> {
        match vals.get(self.marker) {
            Some(Val::One(Some(b))) => std::str::from_utf8(b).ok()?.parse().ok(),
            _ => None,
        }
    }

    /// A line's message as stage 1 had it, for a family of context `vals`.
    pub(super) fn message<'t>(&self, vals: &[Val], text: Cow<'t, str>) -> Cow<'t, str> {
        let Some(end) = self.rule(vals).and_then(|k| self.res[k].find(&text)).map(|m| m.end()) else {
            return text;
        };
        match text {
            Cow::Borrowed(t) => Cow::Borrowed(&t[end..]),
            Cow::Owned(t) => Cow::Owned(t[end..].to_owned()),
        }
    }

    /// A family's [`Prefix`]: its rule's regex, each group of one value on
    /// all its lines pinned to that value.
    pub(super) fn prefix(&self, vals: &[Val], context: &[String]) -> Option<Prefix> {
        let rule = self.rule(vals)?;
        let value = |name: &str| {
            let at = self.groups[rule].iter().find(|&&(_, at)| context[at] == name)?.1;
            match &vals[at] {
                Val::One(Some(b)) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            }
        };
        Some(Prefix {
            rule,
            regex: pin(self.res[rule].as_str(), &value),
            names: self.groups[rule].iter().map(|&(_, at)| context[at].clone()).collect(),
        })
    }
}

/// `re` with each named group made a plain one, or, where `value` gives
/// its name a value, that value (escaped): `^\[(?<uart>\w+)\]` → `^\[(?:uart0)\]`.
pub(super) fn pin(re: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(re.len());
    let mut chars = re.char_indices().peekable();
    // Open groups; the depth of a pinned one, whose text is skipped.
    let (mut depth, mut skip) = (0usize, None);
    // `[…]` nesting (a `]` right after `[` or `[^` is a literal).
    let mut class = 0usize;
    while let Some((i, c)) = chars.next() {
        let keep = skip.is_none();
        let mut put = |c: char| {
            if keep {
                out.push(c);
            }
        };
        match c {
            '\\' => {
                put(c);
                if let Some((_, n)) = chars.next() {
                    put(n);
                }
            }
            '[' => {
                class += 1;
                put(c);
                if let Some(&(_, '^')) = chars.peek() {
                    put(chars.next().expect("peeked").1);
                }
                if let Some(&(_, ']')) = chars.peek() {
                    put(chars.next().expect("peeked").1);
                }
            }
            ']' if class > 0 => {
                class -= 1;
                put(c);
            }
            _ if class > 0 => put(c),
            '(' => {
                depth += 1;
                let rest = &re[i..];
                let named = ["(?<", "(?P<"]
                    .iter()
                    .find(|o| rest.starts_with(**o) && !rest[o.len()..].starts_with(['=', '!']))
                    .and_then(|o| Some((o.len(), rest[o.len()..].find('>')?)));
                match named {
                    Some((open, len)) if keep => {
                        let name = &rest[open..open + len];
                        // The rest of `(?<name>` (ASCII).
                        for _ in 0..open + len {
                            chars.next();
                        }
                        out.push_str("(?:");
                        if let Some(v) = value(name) {
                            out.push_str(&regex::escape(&v));
                            out.push(')');
                            skip = Some(depth);
                        }
                    }
                    _ => put(c),
                }
            }
            ')' => {
                if skip == Some(depth) {
                    skip = None;
                } else {
                    put(c);
                }
                depth = depth.saturating_sub(1);
            }
            _ => put(c),
        }
    }
    out
}

/// A context's id: its fields' values hashed.
pub(super) fn context_id(vals: &[Option<Cow<[u8]>>]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    vals.hash(&mut h);
    h.finish()
}

/// A context's first lines in a chunk, held back from stage 1 until its
/// header and footer are known ([`Sample::boilerplate`]).
#[derive(Default)]
pub(super) struct Sample {
    /// Lines counted.
    pub(super) n: u32,
    /// Per token (values aside), the lines with it.
    pub(super) words: HashMap<Box<str>, u32>,
    /// Per token and place (from the start: 0, 1, 2; from the end: -1, -2,
    /// -3), the message length it was first seen in there, and whether in
    /// another.
    pub(super) places: HashMap<(Box<str>, i8), (usize, bool)>,
    /// The lines held.
    pub(super) held: Vec<Held>,
}

/// A line held back ([`Sample`]): its index in the chunk, line, tokens and
/// fields' values.
pub(super) type Held = (usize, LineNo, Vec<String>, Vec<Option<Vec<u8>>>);

impl Sample {
    /// Add `other`'s counts and lines (another chunk's of the context).
    pub(super) fn absorb(&mut self, other: Sample) {
        self.n += other.n;
        for (w, c) in other.words {
            *self.words.entry(w).or_default() += c;
        }
        for (k, (len, other_len)) in other.places {
            match self.places.get_mut(&k) {
                Some((first, seen)) => *seen |= other_len || *first != len,
                None => {
                    self.places.insert(k, (len, other_len));
                }
            }
        }
        self.held.extend(other.held);
    }

    /// Count a message; `places`: from the start and the end, where a
    /// header or footer may be (`header places`).
    pub(super) fn count(&mut self, toks: &[Cow<str>], places: usize) {
        self.n += 1;
        let len = toks.len();
        for (k, t) in toks.iter().enumerate() {
            let at = if k < places {
                k as i8
            } else if len - k <= places {
                -((len - k) as i8)
            } else {
                continue;
            };
            if is_value(t) {
                continue;
            }
            match self.places.get_mut(&(t.as_ref().into(), at)) {
                Some((first, other)) => *other |= *first != len,
                None => {
                    self.places.insert((t.as_ref().into(), at), (len, false));
                }
            }
        }
        let mut seen: Vec<&str> = toks.iter().map(|t| &**t).filter(|t| !is_value(t)).collect();
        seen.sort_unstable();
        seen.dedup();
        for t in seen {
            match self.words.get_mut(t) {
                Some(c) => *c += 1,
                None => {
                    self.words.insert(t.into(), 1);
                }
            }
        }
    }

    /// The tokens more than half its lines carry (values aside; `header
    /// share`) at one place from the start or the end (the first or last
    /// three: `header places`) in
    /// messages of different lengths: a header or footer the messages share
    /// (`LOG:` first, `Elapsed[us]:` third from last), which stage 1 then
    /// doesn't take for a sign of one message ([`similarity`]). Known before
    /// the context's first comparison, so its first lines can't join a
    /// template on it alone. The words of one message, its lines all as
    /// long, are none (`in state {Idle|Active}`); nor are any with fewer
    /// than 8 lines to go by (`header min`).
    pub(super) fn boilerplate(&self, local: &Local) -> Boiler {
        if self.n < local.s.header_min.max(1) {
            return Boiler::default();
        }
        let placed: std::collections::HashSet<&str> =
            self.places.iter().filter(|(_, (_, other))| *other).map(|((t, _), _)| &**t).collect();
        let least = local.s.header_share * self.n as f32;
        self.words.iter().filter(|&(w, &c)| c as f32 > least && placed.contains(&**w)).map(|(w, _)| w.clone()).collect()
    }
}
