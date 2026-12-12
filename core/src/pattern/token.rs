use super::*;

/// `tok` with each run of word characters holding a digit (and the `.`,
/// `:`, `-` joining such runs) replaced by [`MASK`]: `peer=10.0.3.7` →
/// `peer=<*>`, `2026-10-17` → `<*>`, `abc-12` → `abc-<*>`, `node3` → `<*>`.
/// Bytes written as hex in a row (`ab cd 01 ff`; one with a letter at
/// least), at least, that are one value though some hold no digit: a
/// payload no one described (DLT non-verbose without a FIBEX), a dump. One,
/// whatever its length, so messages of one kind with more or fewer bytes
/// are one pattern; `12 34 56` and `01 02 03` are numbers, each a value.
pub(super) const HEX_RUN: usize = 3;

/// A message's words masked ([`mask`], `local`'s `value` and `literal`
/// rules), a run of [`HEX_RUN`] or more hex bytes as one value
/// ([`BYTES`]).
pub(super) fn masked_words<'t>(words: impl Iterator<Item = &'t str>, local: &Local) -> Vec<Cow<'t, str>> {
    let words: Vec<&str> = words.collect();
    let byte = |w: &&str| w.len() == 2 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let mut out: Vec<Cow<str>> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let run = words[i..].iter().take_while(|w| byte(w)).count();
        // A byte with a letter (`0a`) tells hex bytes from numbers (`12 34
        // 56`, `01 02 03`).
        let hex = |w: &&str| w.bytes().any(|b| b.is_ascii_alphabetic());
        if run >= HEX_RUN && words[i..i + run].iter().any(hex) {
            out.push(Cow::Borrowed(BYTES_STR));
            i += run;
        } else {
            let w = words[i];
            out.push(if local.plain_mask() { mask(w) } else { mask_with(w, local) });
            i += 1;
        }
    }
    out
}

pub(super) fn mask(tok: &str) -> Cow<'_, str> {
    if !tok.bytes().any(|b| b.is_ascii_digit()) {
        return Cow::Borrowed(tok);
    }
    fn push_run(out: &mut String, run: &str) {
        if !run.bytes().any(|b| b.is_ascii_digit()) {
            out.push_str(run);
            return;
        }
        let mut cs = out.chars().rev();
        if let (Some(j @ ('.' | ':' | '-')), Some(MASK)) = (cs.next(), cs.next()) {
            out.truncate(out.len() - j.len_utf8());
        } else {
            out.push(MASK);
        }
    }
    let mut out = String::with_capacity(tok.len());
    let mut start = None;
    for (i, c) in tok.char_indices() {
        if is_word_char(c) {
            start.get_or_insert(i);
        } else {
            if let Some(s) = start.take() {
                push_run(&mut out, &tok[s..i]);
            }
            out.push(c);
        }
    }
    if let Some(s) = start {
        push_run(&mut out, &tok[s..]);
    }
    Cow::Owned(out)
}

/// `tok` masked as [`mask`] does, and as `local`'s rules say: text a
/// `literal` regex finds is kept, text a `value` regex finds masked (where
/// they overlap, the one found first).
pub(super) fn mask_with<'t>(tok: &'t str, local: &Local) -> Cow<'t, str> {
    if local.plain_mask() {
        return mask(tok);
    }
    // (start, end, literal)
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    for (res, lit) in [(&local.literals, true), (&local.values, false)] {
        for re in res {
            spans.extend(re.find_iter(tok).filter(|m| !m.is_empty()).map(|m| (m.start(), m.end(), lit)));
        }
    }
    if spans.is_empty() {
        return mask(tok);
    }
    spans.sort_by_key(|&(s, e, lit)| (s, !lit, std::cmp::Reverse(e)));
    let mut out = String::with_capacity(tok.len());
    let mut at = 0;
    for (s, e, lit) in spans {
        if s < at {
            continue;
        }
        out.push_str(&mask(&tok[at..s]));
        if lit {
            out.push_str(&tok[s..e]);
        } else if !out.ends_with(MASK) {
            out.push(MASK);
        }
        at = e;
    }
    out.push_str(&mask(&tok[at..]));
    Cow::Owned(out)
}

/// A level's name, as levels are read from text (`INFO`, `WARNING`, `ERR`:
/// [`crate::event::level_name`]): with `lone-word`, header, not the message.
pub(super) fn is_level(word: &str) -> bool {
    crate::event::level_name(word.as_bytes()).is_some()
}

/// With `lone-word`: a token among the first `places` holding a level word
/// (`INFO`, `587~DEBUG`): header, as [`Sample::boilerplate`]'s.
pub(super) fn level_token(t: &str, at: usize, local: &Local) -> bool {
    at < local.s.header_places && has_level(t)
}

/// Whether a word of `t` (a run of word characters) is a level ([`is_level`]);
/// on bytes, as it runs for a line's first tokens.
pub(super) fn has_level(t: &str) -> bool {
    let b = t.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut i = 0;
    while i < b.len() {
        if !word(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && word(b[i]) {
            i += 1;
        }
        if (3..=8).contains(&(i - start)) && is_level(&t[start..i]) {
            return true;
        }
    }
    false
}

/// With `lone-word`, a header or footer word of `local`'s context (a level
/// too, where its text holds them): no sign of the message.
pub(super) fn header_word(w: &str, local: &Local) -> bool {
    local.header_words.contains(w) || local.levels && is_level(w)
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(super) fn is_word(atom: &str) -> bool {
    atom.chars().next().is_some_and(is_word_char)
}

/// Atoms of a text, each with what comes before it.
pub(super) type Atoms = Vec<(Sep, String)>;

/// A text with markers split into atoms by character class, each with what
/// comes before it (the first: [`Sep::Tight`] unless the text starts with
/// white space).
pub(super) fn atomize(text: &str) -> Atoms {
    let mut out: Atoms = Vec::new();
    let mut sep = Sep::Tight;
    let mut in_word = false;
    for c in text.chars() {
        if is_word_char(c) {
            if in_word {
                out.last_mut().expect("in a word").1.push(c);
            } else {
                out.push((sep, c.to_string()));
                sep = Sep::Tight;
                in_word = true;
            }
            continue;
        }
        in_word = false;
        if c == EITHER {
            sep = Sep::Either;
        } else if c.is_whitespace() {
            sep = Sep::Space;
        } else {
            out.push((sep, c.to_string()));
            sep = Sep::Tight;
        }
    }
    out
}

/// Parts as a text with markers (a slot: [`ANY`]); the first part's
/// separator left out.
pub(super) fn render(parts: &[Part]) -> String {
    let mut s = String::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            match p.sep {
                Sep::Space => s.push(' '),
                Sep::Tight => {}
                Sep::Either => s.push(EITHER),
            }
        }
        match &p.atom {
            Atom::Lit(l) => s.push_str(l),
            Atom::Slot(_) => s.push(ANY),
        }
    }
    s
}
