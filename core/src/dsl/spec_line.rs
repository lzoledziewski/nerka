//! Spec lines of checks, lifecycles and profiles: `NAME: CLAUSE; CLAUSE`,
//! each clause a keyword and the rest. The split and the byte positions
//! errors point to are the same for each; what a clause means is theirs.

use super::DslError;

/// A spec line split: its name (as typed, untrimmed) and its clauses.
pub(crate) struct SpecLine<'a> {
    pub name: &'a str,
    /// Where the name starts (after leading spaces).
    pub name_at: usize,
    pub clauses: Vec<Clause<'a>>,
}

/// One clause: its keyword and the rest, trimmed, with where each starts.
pub(crate) struct Clause<'a> {
    pub word: &'a str,
    pub at: usize,
    pub rest: &'a str,
    pub rest_at: usize,
}

/// Split `spec` at its first `:` into a name and clauses (empty ones left
/// out); without a `:`, an error at 0 saying `expected`.
pub(crate) fn split<'a>(spec: &'a str, expected: &str) -> Result<SpecLine<'a>, DslError> {
    let Some(colon) = spec.find(':') else {
        return Err(DslError { msg: expected.to_owned(), pos: 0 });
    };
    let mut out = Vec::new();
    let mut at = colon + 1;
    for clause in clauses(&spec[colon + 1..]) {
        let start = at + clause.len() - clause.trim_start().len();
        at += clause.len() + 1;
        let c = clause.trim();
        if c.is_empty() {
            continue;
        }
        let (word, rest) = c.split_once(char::is_whitespace).unwrap_or((c, ""));
        let rest_at = start + word.len() + (rest.len() - rest.trim_start().len()) + usize::from(!rest.is_empty());
        out.push(Clause { word, at: start, rest: rest.trim(), rest_at });
    }
    Ok(SpecLine { name: &spec[..colon], name_at: spec.len() - spec.trim_start().len(), clauses: out })
}

/// A spec's clauses: its text split at each `;` that isn't inside a library
/// query `{…}`, a string `"…"` or a regex `/…/` (a `;` in a regex or in a
/// query's name cut the clause; checks use it too).
pub(crate) fn clauses(text: &str) -> Vec<&str> {
    let (mut out, mut start, mut braces) = (Vec::new(), 0, 0usize);
    let (mut quote, mut escaped, mut prev) = (None::<char>, false, ' ');
    for (i, c) in text.char_indices() {
        let before = std::mem::replace(&mut prev, c);
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' => quote = Some('"'),
            // A regex starts where a value does: a `/` inside `{…}` is a
            // parameter's value (`path=/a/b`), one after a word a label's
            // level (`labels system/vision`).
            '/' if braces == 0 && (before.is_whitespace() || "(~!=&|<>".contains(before)) => quote = Some('/'),
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            ';' if braces == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_splits_into_clauses_with_their_positions() {
        let s = "  n: lines  apid == NAV ;; reset uptime;gap";
        let l = split(s, "x").unwrap();
        assert_eq!((l.name, l.name_at), ("  n", 2));
        let got: Vec<_> = l.clauses.iter().map(|c| (c.word, c.at, c.rest, c.rest_at)).collect();
        assert_eq!(got, [("lines", 5, "apid == NAV", 12), ("reset", 27, "uptime", 33), ("gap", 40, "", 43)]);
        assert_eq!(&s[got[0].3..got[0].3 + 4], "apid");
        let e = split("no colon", "expected NAME:").err().unwrap();
        assert_eq!((e.msg.as_str(), e.pos), ("expected NAME:", 0));
    }
}
