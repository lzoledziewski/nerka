use super::*;

/// Lines of one set: how many, the first and the last.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub count: u64,
    pub first: LineNo,
    pub last: LineNo,
}

impl Tally {
    pub(super) fn add(&mut self, o: Tally) {
        if o.count == 0 {
        } else if self.count == 0 {
            *self = o;
        } else {
            self.count += o.count;
            self.first = self.first.min(o.first);
            self.last = self.last.max(o.last);
        }
    }
}

/// Lines per set: set A's, and set B's in a comparison (else none).
pub type Sides = [Tally; 2];

/// One line of set `side`.
pub(super) fn one(side: usize, line: LineNo) -> Sides {
    let mut s = Sides::default();
    s[side] = Tally { count: 1, first: line, last: line };
    s
}

pub(super) fn add_sides(a: &mut Sides, b: &Sides) {
    for (x, y) in a.iter_mut().zip(b) {
        x.add(*y);
    }
}

pub(super) fn total(s: &Sides) -> u64 {
    s[0].count + s[1].count
}

/// The first line: set A's, if it has lines there.
pub(super) fn first_of(s: &Sides) -> LineNo {
    if s[0].count > 0 { s[0].first } else { s[1].first }
}

/// Most lines first, then by first line.
pub(super) fn by_count(a: &Sides, b: &Sides) -> std::cmp::Ordering {
    total(b).cmp(&total(a)).then(first_of(a).cmp(&first_of(b)))
}

/// The values a slot took.
#[derive(Debug, Clone, Default)]
pub struct Slot {
    /// Most lines first (in a pattern; while grouping, as found).
    pub values: Vec<SlotValue>,
    /// It took more than [`MAX_VALUES`] values; those past it aren't kept.
    pub overflow: bool,
    /// A value may be empty or span white space.
    pub(super) wide: bool,
    /// Made or joined by a stage-2 merge: its values are each template's
    /// cut of its messages, and two templates of one message may cut it
    /// differently (one had a slot where the other had words: `"GET`
    /// beside `GET`, a user id beside a request id), so the same text could
    /// be a different value on each's lines. [`reread`] reads them from the
    /// lines instead.
    pub(super) stretch: bool,
}

#[derive(Debug, Clone)]
pub struct SlotValue {
    /// With the markers.
    pub(super) text: String,
    /// Its lines per set.
    pub sides: Sides,
}

impl SlotValue {
    /// Its lines (both sets).
    pub fn count(&self) -> u64 {
        total(&self.sides)
    }
    pub fn first(&self) -> LineNo {
        first_of(&self.sides)
    }
    pub fn last(&self) -> LineNo {
        if self.sides[0].count > 0 { self.sides[0].last } else { self.sides[1].last }
    }

    /// Whether it is a value: not text around a stage-1 slot (one chunk's
    /// template had a slot where another's had words), whose lines' values
    /// weren't read (the re-read: lines its pattern's regex missed).
    pub fn is_known(&self) -> bool {
        !self.text.contains(ANY)
    }

    /// The value: masked parts as `<*>`, empty as `∅`, one not known as
    /// `(not read)`.
    pub fn value(&self) -> String {
        if self.text.is_empty() {
            return "∅".into();
        }
        if !self.is_known() {
            return NOT_READ.into();
        }
        self.text.replace([MASK, ANY, BYTES], "<*>").replace(EITHER, " ").replace(REST, "…")
    }
}

impl Slot {
    pub(super) fn add(&mut self, text: &str, sides: &Sides) {
        if let Some(v) = self.values.iter_mut().find(|v| v.text == text) {
            add_sides(&mut v.sides, sides);
        } else if self.values.len() < MAX_VALUES {
            self.values.push(SlotValue { text: text.to_owned(), sides: *sides });
        } else {
            self.overflow = true;
        }
    }

    pub(super) fn join(&mut self, other: Slot) {
        for v in other.values {
            self.add(&v.text, &v.sides);
        }
        self.overflow |= other.overflow;
        self.wide |= other.wide;
        self.stretch |= other.stretch;
    }

    /// Whether a value of it isn't known ([`SlotValue::is_known`]).
    pub fn unread(&self) -> bool {
        self.values.iter().any(|v| !v.is_known())
    }

    /// Whether its values are to be read from the lines ([`reread`]).
    pub(super) fn to_read(&self) -> bool {
        self.stretch || self.unread()
    }

    /// A state: all its values known, at least two, one of them on more than
    /// one line, and each with a letter (not only a masked number) or empty.
    pub fn is_state(&self) -> bool {
        let lines: u64 = self.values.iter().map(SlotValue::count).sum();
        !self.overflow
            && !self.unread()
            && self.values.len() >= 2
            && lines > self.values.len() as u64
            && self.values.iter().all(|v| v.text.is_empty() || v.text.chars().any(char::is_alphabetic))
    }

    pub(super) fn regex(&self, re: &mut String, loose: bool) {
        if self.is_state() {
            re.push_str("(?:");
            for (j, v) in self.values.iter().enumerate() {
                if j > 0 {
                    re.push('|');
                }
                text_regex(&v.text, re, loose);
            }
            re.push(')');
        } else if self.wide {
            re.push_str(".*?");
        } else {
            re.push_str(r"\S+");
        }
    }
}

/// What comes before a part: white space (`a b`), nothing (`gear` `=`), or
/// either (the pattern's messages differ).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sep {
    Space,
    Tight,
    Either,
}

#[derive(Debug, Clone)]
pub(super) enum Atom {
    /// A word (letters, digits, `_`), another character, or [`MASK`].
    Lit(Box<str>),
    Slot(Slot),
}

#[derive(Debug, Clone)]
pub(super) struct Part {
    pub(super) sep: Sep,
    pub(super) atom: Atom,
}

/// A piece of a pattern's template ([`Pattern::pieces`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Text, with its spaces (a masked value in it: `<*>`).
    Text(String),
    /// A slot of any value: `<*>`.
    Any,
    /// A state's values, most lines first (`∅`: none).
    State(Vec<String>),
}

/// One pattern: a message template and where it occurs.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub(super) parts: Vec<Part>,
    /// Its lines per set.
    pub sides: Sides,
    /// Not a template: lines of its token count that fit none, past the
    /// templates kept (8192 per chunk of lines).
    pub unsorted: bool,
    /// Fields with one value on all its lines (and not on all patterns'):
    /// `(name, value)`.
    pub fields: Vec<(String, String)>,
    /// Its lines per set, ascending, with [`PatternOptions::lines`] (else
    /// none).
    pub lines: [Vec<LineNo>; 2],
    /// The stage-1 templates it holds (ids given in [`group()`]).
    pub(super) ids: Vec<u32>,
    /// Its masked values may be any text (`value` rules): their regex is
    /// any token's.
    pub(super) loose: bool,
    /// The `prefix` rule its lines' messages were cut by, if one.
    pub(super) prefix: Option<Prefix>,
    /// Its lines have no value for the field grouped (a text log's in a view
    /// with a DLT): their whole line was grouped, and its queries match
    /// `raw`.
    pub(super) whole_line: bool,
}

/// A pattern's `prefix`: what its queries put before the message.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Prefix {
    /// The rule (an index into [`PatternConfig::prefixes`]).
    pub(super) rule: usize,
    /// Its regex, anchored, a group of one value on all the pattern's lines
    /// pinned to it ([`pin`]).
    pub(super) regex: String,
    /// Its groups' names: fields of the pattern, but not of the source,
    /// so not in its NFD (the regex holds them).
    pub(super) names: Vec<String>,
}

impl Pattern {
    /// Its lines (both sets).
    pub fn count(&self) -> u64 {
        total(&self.sides)
    }
    pub fn first(&self) -> LineNo {
        first_of(&self.sides)
    }
    pub fn last(&self) -> LineNo {
        if self.sides[0].count > 0 { self.sides[0].last } else { self.sides[1].last }
    }

    /// The template: `<*>` where messages differ, a state's values as
    /// `{D|P|N}`.
    pub fn template(&self) -> String {
        let mut s = String::new();
        for p in self.pieces() {
            match p {
                Piece::Text(t) => s.push_str(&t),
                Piece::Any => s.push_str("<*>"),
                Piece::State(vs) => {
                    s.push('{');
                    s.push_str(&vs.join("|"));
                    s.push('}');
                }
            }
        }
        s
    }

    /// The template in pieces, to show each as it is: text (masked values
    /// in it as `<*>`), slots of any value, and states with their values.
    pub fn pieces(&self) -> Vec<Piece> {
        fn text(out: &mut Vec<Piece>, s: &str) {
            match out.last_mut() {
                Some(Piece::Text(t)) => t.push_str(s),
                _ => out.push(Piece::Text(s.to_owned())),
            }
        }
        let mut out = Vec::new();
        let punct = |p: &Part| matches!(&p.atom, Atom::Lit(l) if !is_word(l) && !is_mask(l));
        for (i, p) in self.parts.iter().enumerate() {
            // Either: a space, but next to punctuation (`[{INFO|WARN}]`).
            let space = i > 0
                && match p.sep {
                    Sep::Space => true,
                    Sep::Tight => false,
                    Sep::Either => !punct(p) && !punct(&self.parts[i - 1]),
                };
            if space {
                text(&mut out, " ");
            }
            match &p.atom {
                Atom::Lit(l) => text(&mut out, &l.replace([MASK, BYTES], "<*>").replace(REST, "…")),
                Atom::Slot(slot) if slot.is_state() => {
                    out.push(Piece::State(slot.values.iter().map(SlotValue::value).collect()))
                }
                Atom::Slot(_) => out.push(Piece::Any),
            }
        }
        out
    }

    /// Its slots, in order, with the values they took.
    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.parts.iter().filter_map(|p| match &p.atom {
            Atom::Slot(s) => Some(s),
            Atom::Lit(_) => None,
        })
    }

    /// A regex matching every message of the pattern, whole.
    pub fn regex(&self) -> String {
        self.regex_named(&[])
    }

    /// [`Self::regex`], each state slot captured by the group of its name in
    /// `states` (in order; past them, not captured).
    pub(super) fn regex_named(&self, states: &[String]) -> String {
        parts_regex(&self.parts, states, self.loose)
    }

    /// Names for its states, as signals: the word before each (`gear=` →
    /// `gear`), else `state`; numbered where taken. Names are lower case
    /// letters, digits and `_`.
    pub fn state_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (i, p) in self.parts.iter().enumerate() {
            let Atom::Slot(s) = &p.atom else { continue };
            if !s.is_state() {
                continue;
            }
            let word = self.parts[..i].iter().rev().take(3).find_map(|q| match &q.atom {
                Atom::Lit(l) if is_word(l) && l.chars().any(char::is_alphabetic) => Some(l.to_lowercase()),
                _ => None,
            });
            let mut base: String = word
                .unwrap_or_else(|| "state".into())
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
                base = format!("s_{base}");
            }
            let mut name = base.clone();
            let mut n = 2;
            while out.contains(&name) {
                name = format!("{base}_{n}");
                n += 1;
            }
            out.push(name);
        }
        out
    }
}

/// A pattern as a library query ([`Patterns::library_query`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryQuery {
    /// Its name: its first words (`gear`, `session_to`).
    pub name: String,
    /// NFD finding its lines, each state captured by a named group.
    pub nfd: String,
    /// The groups: its states, as enum signals.
    pub states: Vec<String>,
}

/// The regex of a template's `parts`: each state slot captured by the
/// group of its name in `states` (in order; past them, not captured);
/// `loose`: masked values any text ([`text_regex`]).
pub(super) fn parts_regex(parts: &[Part], states: &[String], loose: bool) -> String {
    let mut re = String::from(r"^\s*");
    let mut k = 0;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            re.push_str(sep_regex(p.sep));
        }
        match &p.atom {
            Atom::Lit(l) => text_regex(l, &mut re, loose),
            Atom::Slot(s) if s.is_state() && k < states.len() => {
                re.push_str(&format!("(?<{}>", states[k]));
                s.regex(&mut re, loose);
                re.push(')');
                k += 1;
            }
            Atom::Slot(s) => s.regex(&mut re, loose),
        }
    }
    re.push_str(r"\s*$");
    re
}

pub(super) fn sep_regex(sep: Sep) -> &'static str {
    match sep {
        Sep::Space => r"\s+",
        Sep::Tight => "",
        Sep::Either => r"\s*",
    }
}

/// A regex for a text with markers; `loose`: a masked value is any text
/// (`value` rules), not only what [`mask`] masks.
pub(super) fn text_regex(text: &str, re: &mut String, loose: bool) {
    let mut buf = [0u8; 4];
    for c in text.chars() {
        match c {
            // What `mask` replaces: digit-holding word runs and the `.`,
            // `:`, `-` between them.
            MASK if loose => re.push_str(r"\S+?"),
            MASK => re.push_str(r"[\w.:\-]+"),
            BYTES => re.push_str(r"[0-9A-Fa-f]{2}(?:\s+[0-9A-Fa-f]{2})*"),
            ANY => re.push_str(".*?"),
            REST => re.push_str(".*"),
            EITHER => re.push_str(r"\s*"),
            c if c.is_whitespace() => re.push_str(r"\s+"),
            c => re.push_str(&regex::escape(c.encode_utf8(&mut buf))),
        }
    }
}

/// The patterns of a source's lines, most lines first.
#[derive(Debug, Clone)]
pub struct Patterns {
    /// The field grouped; `None`: the line.
    pub field: Option<String>,
    pub patterns: Vec<Pattern>,
    /// Lines looked at, per set (those `ignore` rules leave out aside).
    pub lines: [u64; 2],
    pub stats: PatternStats,
}

/// How a run went: what tuning looks at.
#[derive(Debug, Clone, Default)]
pub struct PatternStats {
    /// Stage 1's templates.
    pub templates: usize,
    pub stage1: Duration,
    pub stage2: Duration,
    /// Stage 2: templates kept apart from a pattern alike enough, because
    /// the merge would make more new slots than `new-slots`, …
    pub apart: usize,
    /// … a side longer than `side` (or two phrases), …
    pub side: usize,
    /// … or a rule (`keep`, `apart`, `max-slots`).
    pub rules: usize,
    /// Lines left out by `ignore` rules, per set.
    pub ignored: [u64; 2],
}

impl Patterns {
    /// Lines looked at (both sets).
    pub fn total(&self) -> u64 {
        self.lines[0] + self.lines[1]
    }

    /// A configuration rule leaving `p`'s lines out ([`PatternConfig`]):
    /// scoped by the fields that tell it apart, its messages by its regex
    /// (`apid == "NAV": ignore /^\s*heartbeat\s*$/`).
    pub fn ignore_rule(&self, p: &Pattern) -> String {
        let quote = |v: &str| {
            let mut q = String::from('"');
            for c in v.chars() {
                if c == '"' || c == '\\' {
                    q.push('\\');
                }
                q.push(c);
            }
            q.push('"');
            q
        };
        let scope: Vec<String> = p.fields.iter().map(|(n, v)| format!("{n} == {}", quote(v))).collect();
        let scope = if scope.is_empty() { "*".to_owned() } else { scope.join(" AND ") };
        format!("{scope}: ignore /{}/", p.regex().replace('/', "\\/"))
    }

    /// `p` as a library query: its query, with each state captured by a
    /// group named for it, so the query makes enum signals of them
    /// (`gear=(?<gear>(?:D|P|N))`: `@gear`).
    pub fn library_query(&self, p: &Pattern) -> LibraryQuery {
        let states = p.state_names();
        let mut words = Vec::new();
        for piece in p.pieces() {
            if let Piece::Text(t) = piece {
                for w in
                    t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
                {
                    if words.len() < 3 {
                        words.push(w.to_lowercase());
                    }
                }
            }
        }
        let mut name = words.join("_");
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            name = format!("pattern_{name}").trim_end_matches('_').to_owned();
        }
        let nfd = self.query_with(p, &p.regex_named(&states));
        LibraryQuery { name, nfd, states }
    }

    /// NFD finding the lines of `p`, e.g. `apid == "NAV" AND payload ~ /^…$/`.
    pub fn query(&self, p: &Pattern) -> String {
        self.query_with(p, &p.regex())
    }

    pub(super) fn query_with(&self, p: &Pattern, re: &str) -> String {
        let mut q = String::new();
        let re = match &p.prefix {
            Some(pre) => Cow::Owned(format!("{}{}", pre.regex, re.strip_prefix('^').unwrap_or(re))),
            None => Cow::Borrowed(re),
        };
        let own = |name: &String| p.prefix.as_ref().is_some_and(|pre| pre.names.contains(name));
        for (name, value) in p.fields.iter().filter(|(n, _)| !own(n)) {
            q.push_str(name);
            q.push_str(" == \"");
            for c in value.chars() {
                if c == '"' || c == '\\' {
                    q.push('\\');
                }
                q.push(c);
            }
            q.push_str("\" AND ");
        }
        q.push_str(if p.whole_line { "raw" } else { self.field.as_deref().unwrap_or("raw") });
        q.push_str(" ~ /");
        q.push_str(&re.replace('/', r"\x2f"));
        q.push('/');
        q
    }
}
