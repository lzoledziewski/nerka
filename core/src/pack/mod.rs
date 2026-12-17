//! Query packs: shareable libraries of NFD queries (see `docs/dev/search-manager.md`).
//!
//! A pack is a text file of queries; its name is the namespace, so queries
//! are identified as `pack.query`. A query has NFD text, an optional parent
//! (its full meaning is `parent AND own text`), labels, parameters and an
//! optional colour. NFD itself knows nothing about packs: picking from a
//! [`Library`] expands into plain NFD ([`expand`]), with provenance.
//!
//! File format (`*.nerka-pack`, UTF-8):
//!
//! ```text
//! # A comment: '#' at the start of a line, or ' #' followed by a space.
//! pack vision                      # first non-comment line: the pack name
//!                                  # (quoted if it has spaces: pack "camera team")
//!
//! query cam_scope(ecu, cam)  labels: system/vision
//!     ecu == $ecu AND ctid == $cam
//!
//! query frame_drops(cam)  parent: cam_scope  labels: system/vision, perf  color: violet
//!     payload ~ /$cam frame drop/
//!
//! ## Frames the camera dropped. Note lines ('##') right above a query
//! ## are its note: what it is for, for people and tools reading packs.
//! query "xyz logs"  parent: "vision.cam scope"
//!     apid == XYZ
//! ```
//!
//! ```text
//! file    := comment* "pack" PNAME query*
//! PNAME   := NAME | '"' text '"'                   -- quoted like a QNAME
//! query   := note* "query" QNAME [ "(" PARAM ("," PARAM)* ")" ] attr*  NEWLINE  body
//! QNAME   := NAME | '"' text '"'                   -- quoted: spaces allowed,
//!                                                     no . " # : at all
//! attr    := "parent:" (NAME | NAME "." NAME       -- same pack, or pack.query
//!                      | '"' [text "."] text '"')  -- quoted, for PNAMEs
//!                                                     and QNAMEs
//!          | "labels:" LABEL ("," LABEL)*          -- LABEL: seg ("/" seg)*
//!          | "color:" (lowercase name | "#" 6 hex digits)
//!          | "signals:" GROUP ":" OPTS ("," GROUP ":" OPTS)*  -- OPTS: a saved signal's
//!                                                     options, `:`-separated: num, enum,
//!                                                     time, filtered, per(LIFECYCLE),
//!                                                     default(VALUE) (no `,` in a VALUE)
//! body    := indented lines (the NFD text, kept verbatim), up to the next
//!            line that starts in column 1
//! note    := "##" [" "] text NEWLINE                -- in column 1, directly
//!                                                     above the header (a blank
//!                                                     or other line in between
//!                                                     makes it a comment)
//! NAME    := [A-Za-z_][A-Za-z0-9_]*                -- also PARAM
//! ```
//!
//! Inside the body, `$name` or `${name}` is a parameter. It must be
//! declared in the query's own parameter list. `$$` is a literal `$`, as is
//! a `$` not followed by a name (the regex anchor in `/down$/`), and `\$`
//! inside a regex or string. Comments are not recognised inside bodies.
//!
//! The body must be valid NFD once parameters are substituted; the parser
//! checks the syntax (field names can only be checked against a source).
//! Every error carries the file, line and column.

mod expand;
mod parser;
mod usage;
mod write;

use std::fmt;
use std::path::{Path, PathBuf};

pub use expand::{
    ExpandError, Expansion, ParamValue, ParamValues, Params, Part, Pick, Role, Selection, expand, expand_values,
    first_values, instances,
};
pub use parser::parse_pack;
pub use usage::{Usage, default_usage_path};
pub use write::{create_pack_file, format_query, params_in, remove_query, rename_query, upsert_query};

/// File extension of pack files when a directory is loaded.
pub const PACK_EXTENSION: &str = "nerka-pack";

/// The per-user pack directory (`<config dir>/packs`).
pub fn default_dir() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("packs"))
}

/// One query of a pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackQuery {
    /// Short id, unique within the pack.
    pub id: String,
    /// As written: `name` (same pack) or `pack.name`.
    pub parent: Option<String>,
    pub labels: Vec<String>,
    /// Declared parameter names, in order.
    pub params: Vec<String>,
    pub color: Option<String>,
    /// Kinds pinned for the query's named groups (`signals: speed:num`);
    /// other groups get theirs from the values.
    pub signals: Vec<(String, crate::signal::SignalOptions)>,
    /// NFD text with `$param` placeholders, dedented, lines joined by `\n`.
    pub text: String,
    /// What the query is for (its `##` lines, joined by `\n`); empty for none.
    pub note: String,
    /// 0-based line of the `query` header in the file.
    pub line: usize,
    /// 0-based line where its block starts: its first note line, else `line`.
    pub start_line: usize,
    /// 0-based line of the last body line (the block is `start_line..=end_line`).
    pub end_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    /// Where it was loaded from (a display name for packs parsed from text).
    pub file: String,
    /// In file order.
    pub queries: Vec<PackQuery>,
}

impl Pack {
    pub fn query(&self, id: &str) -> Option<&PackQuery> {
        self.queries.iter().find(|q| q.id == id)
    }

    /// Qualified id of the query's parent (`pack.query`), if it has one.
    pub fn parent_of(&self, q: &PackQuery) -> Option<String> {
        q.parent.as_ref().map(|p| if p.contains('.') { p.clone() } else { format!("{}.{p}", self.name) })
    }
}

/// A pack file problem. Positions are 0-based; `Display` shows them 1-based
/// as `file:line:col: message`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct PackError {
    pub file: String,
    /// `(line, column)`, column in characters; `None` for whole-file
    /// problems such as I/O errors.
    pub pos: Option<(usize, usize)>,
    pub msg: String,
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pos {
            Some((l, c)) => write!(f, "{}:{}:{}: {}", self.file, l + 1, c + 1, self.msg),
            None => write!(f, "{}: {}", self.file, self.msg),
        }
    }
}

/// All loaded packs. Pack names must be unique.
#[derive(Debug, Clone, Default)]
pub struct Library {
    packs: Vec<Pack>,
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn packs(&self) -> &[Pack] {
        &self.packs
    }

    pub fn add(&mut self, pack: Pack) -> Result<(), PackError> {
        if let Some(other) = self.packs.iter().find(|p| p.name == pack.name) {
            return Err(PackError {
                file: pack.file,
                pos: None,
                msg: format!("pack '{}' is already loaded from {}", pack.name, other.file),
            });
        }
        self.packs.push(pack);
        Ok(())
    }

    /// Load a pack file, or every `*.nerka-pack` file in a directory (not
    /// recursive, in file-name order).
    pub fn load(&mut self, path: &Path) -> Result<(), PackError> {
        let io_err = |e: std::io::Error| PackError { file: path.display().to_string(), pos: None, msg: e.to_string() };
        if path.is_dir() {
            let mut files: Vec<PathBuf> = std::fs::read_dir(path)
                .map_err(io_err)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == PACK_EXTENSION))
                .collect();
            files.sort();
            return files.iter().try_for_each(|f| self.load(f));
        }
        let text = std::fs::read_to_string(path).map_err(io_err)?;
        self.add(parse_pack(&path.display().to_string(), &text)?)
    }

    /// Like [`load`](Self::load), but a bad file doesn't stop the others in
    /// a directory: every pack that parses is added, and the errors are
    /// returned.
    pub fn load_lenient(&mut self, path: &Path) -> Vec<PackError> {
        if !path.is_dir() {
            return self.load(path).err().into_iter().collect();
        }
        let files = match std::fs::read_dir(path) {
            Ok(rd) => {
                let mut v: Vec<PathBuf> = rd
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == PACK_EXTENSION))
                    .collect();
                v.sort();
                v
            }
            Err(e) => return vec![PackError { file: path.display().to_string(), pos: None, msg: e.to_string() }],
        };
        files.iter().filter_map(|f| self.load(f).err()).collect()
    }

    /// Write `q` into the file of pack `pack` ([`upsert_query`]: replaced
    /// if its id exists, appended otherwise) and reload that pack. Nothing
    /// is written if the result wouldn't parse.
    pub fn save_query(&mut self, pack: &str, q: &PackQuery) -> Result<(), PackError> {
        self.rewrite(pack, |file, text| upsert_query(file, text, q))
    }

    /// Replace query `old` of pack `pack` with `q`, which may have a new
    /// name (in place, so the file keeps its order). Fails if another query
    /// already has `q`'s name.
    pub fn rename_query(&mut self, pack: &str, old: &str, q: &PackQuery) -> Result<(), PackError> {
        self.rewrite(pack, |file, text| rename_query(file, text, old, q))
    }

    /// Delete query `id` from pack `pack`'s file.
    pub fn remove_query(&mut self, pack: &str, id: &str) -> Result<(), PackError> {
        self.rewrite(pack, |file, text| remove_query(file, text, id))
    }

    /// Read a pack's file, change its text, write it back and reload it.
    fn rewrite(
        &mut self,
        pack: &str,
        change: impl FnOnce(&str, &str) -> Result<String, PackError>,
    ) -> Result<(), PackError> {
        let Some(i) = self.packs.iter().position(|p| p.name == pack) else {
            return Err(PackError { file: pack.to_owned(), pos: None, msg: format!("pack '{pack}' isn't loaded") });
        };
        let file = self.packs[i].file.clone();
        let io_err = |e: std::io::Error| PackError { file: file.clone(), pos: None, msg: e.to_string() };
        let text = std::fs::read_to_string(&file).map_err(io_err)?;
        let new = change(&file, &text)?;
        crate::write_atomic(&file, &new).map_err(io_err)?;
        self.packs[i] = parse_pack(&file, &new)?;
        Ok(())
    }

    /// The pack and query for a qualified id (`pack.query`).
    pub fn get(&self, qualified: &str) -> Option<(&Pack, &PackQuery)> {
        let (pack, id) = qualified.split_once('.')?;
        let p = self.packs.iter().find(|p| p.name == pack)?;
        Some((p, p.query(id)?))
    }

    /// The `signals:` entries of query `q` (of pack `pack`, saved or about
    /// to be) for groups that no regex of it or its parents captures: a
    /// typo, or a group renamed or removed since (owner, 2026-11-15: they
    /// are removed when the query is saved, with a warning). An entry with
    /// a value isn't one: the query feeds that signal its value.
    pub fn stale_signals(&self, pack: &str, q: &PackQuery) -> Vec<String> {
        let mut groups = captured_groups(&q.text);
        let mut parent = q.parent.as_ref().map(|p| if p.contains('.') { p.clone() } else { format!("{pack}.{p}") });
        // A parent cycle is an expansion error; stop after a few anyway.
        for _ in 0..64 {
            let Some((p, pq)) = parent.as_deref().and_then(|id| self.get(id)) else { break };
            groups.extend(captured_groups(&pq.text));
            parent = p.parent_of(pq);
        }
        // `$cam` and `${cam}` are one parameter.
        let same = |s: &str| render(s, false, |n, _, _| Ok::<_, ()>(format!("${{{n}}}")), |_| ()).unwrap_or_default();
        let groups: Vec<String> = groups.iter().map(|g| same(g)).collect();
        // An entry with a value feeds its signal without the group.
        (q.signals.iter())
            .filter(|(g, o)| o.value.is_none() && !groups.contains(&same(g)))
            .map(|(g, _)| g.clone())
            .collect()
    }

    /// [`stale_signals`](Self::stale_signals) of every loaded query:
    /// (qualified id, group).
    pub fn all_stale_signals(&self) -> Vec<(String, String)> {
        self.packs
            .iter()
            .flat_map(|p| p.queries.iter().map(move |q| (p, q)))
            .flat_map(|(p, q)| {
                self.stale_signals(&p.name, q).into_iter().map(move |g| (format!("{}.{}", p.name, q.id), g))
            })
            .collect()
    }

    /// Every query (qualified ids, library order) with `label` or a label
    /// below it (`system` matches `system/vision`).
    pub fn with_label(&self, label: &str) -> Vec<String> {
        let label = label.trim_end_matches('/');
        let under = |l: &str| l == label || l.strip_prefix(label).is_some_and(|r| r.starts_with('/'));
        self.packs
            .iter()
            .flat_map(|p| p.queries.iter().map(move |q| (p, q)))
            .filter(|(_, q)| q.labels.iter().any(|l| under(l)))
            .map(|(p, q)| format!("{}.{}", p.name, q.id))
            .collect()
    }

    /// Qualified ids of the queries whose name, labels, note or text
    /// contain every word of `text` (ignoring case), in library order.
    pub fn search(&self, text: &str) -> Vec<String> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        self.packs
            .iter()
            .flat_map(|p| p.queries.iter().map(move |q| (p, q)))
            .filter(|(p, q)| {
                let hay = format!("{}.{}\n{}\n{}\n{}", p.name, q.id, q.labels.join(","), q.note, q.text);
                let hay = hay.to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .map(|(p, q)| format!("{}.{}", p.name, q.id))
            .collect()
    }

    /// All labels in use, sorted, without duplicates.
    pub fn labels(&self) -> Vec<&str> {
        let mut v: Vec<&str> =
            self.packs.iter().flat_map(|p| &p.queries).flat_map(|q| q.labels.iter().map(String::as_str)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Where a piece of query text sits: parameters are escaped for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ctx {
    /// Outside regexes and strings, e.g. `ecu == $ecu`.
    Bare,
    /// Inside `/…/`.
    Regex,
    /// Inside `"…"`.
    Str,
}

/// Walk a query body the way the NFD lexer does, copying text and calling
/// `param(name, ctx, pos)` for every parameter. With `collapse`, runs of
/// whitespace outside regexes and strings become one space (and the
/// result is trimmed), so a multi-line body becomes one line.
pub(crate) fn render<E>(
    text: &str,
    collapse: bool,
    mut param: impl FnMut(&str, Ctx, usize) -> Result<String, E>,
    unterminated: impl Fn(usize) -> E,
) -> Result<String, E> {
    let mut out = String::with_capacity(text.len());
    let mut ctx = Ctx::Bare;
    let mut chars = text.char_indices().peekable();
    let is_name_start = |c: char| c.is_ascii_alphabetic() || c == '_';
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    while let Some((i, c)) = chars.next() {
        match (c, ctx) {
            ('$', _) => match chars.peek().map(|&(_, n)| n) {
                Some('$') => {
                    chars.next();
                    out.push('$');
                }
                Some('{') => {
                    chars.next();
                    let start = i + 2;
                    let end = text[start..].find('}').map(|e| start + e).ok_or_else(|| unterminated(i))?;
                    while chars.peek().is_some_and(|&(j, _)| j <= end) {
                        chars.next();
                    }
                    out.push_str(&param(&text[start..end], ctx, i)?);
                }
                Some(n) if is_name_start(n) => {
                    let end = text[i + 1..].find(|ch: char| !is_name(ch)).map_or(text.len(), |e| i + 1 + e);
                    while chars.peek().is_some_and(|&(j, _)| j < end) {
                        chars.next();
                    }
                    out.push_str(&param(&text[i + 1..end], ctx, i)?);
                }
                _ => out.push('$'),
            },
            ('\\', Ctx::Regex | Ctx::Str) => {
                out.push('\\');
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            }
            ('/', Ctx::Bare) => {
                ctx = Ctx::Regex;
                out.push(c);
            }
            ('"', Ctx::Bare) => {
                ctx = Ctx::Str;
                out.push(c);
            }
            ('/', Ctx::Regex) | ('"', Ctx::Str) => {
                ctx = Ctx::Bare;
                out.push(c);
            }
            (c, Ctx::Bare) if collapse && c.is_whitespace() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            (c, _) => out.push(c),
        }
    }
    if collapse && out.ends_with(' ') {
        out.pop();
    }
    Ok(out)
}

/// Can `s` name a query? A NAME, or any text without `.`, `"`, `#`, `:`
/// or control characters that doesn't start or end with a space. Names
/// that aren't a NAME are quoted in pack files: `query "xyz logs"`.
pub fn is_query_name(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| matches!(c, '.' | '"' | '#' | ':') || c.is_control())
}

/// Is `s` a valid pack, query or parameter name (`[A-Za-z_][A-Za-z0-9_]*`)?
pub fn is_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `s` (a signal's name or an option's value from a `signals:` line) with
/// its parameters filled in as written (`$$` is `$`); `None` if one has no
/// value.
pub fn fill_params(s: &str, params: &Params) -> Option<String> {
    render(s, false, |name, _, _| params.get(name).map(|v| v.value.clone()).ok_or(()), |_| ()).ok()
}

/// Is `s` a name once its parameters are filled in with a name's
/// characters (`drops_$cam`, `ecu_${n}`)?
pub fn is_name_with_params(s: &str) -> bool {
    render(s, false, |_, _, _| Ok::<_, ()>("x".to_owned()), |_| ()).is_ok_and(|t| is_name(&t))
}

/// A `signals:` entry (`drops_$cam` with its options) for one instance:
/// its parameters filled in from `params`. `None` if one has no value or
/// the name filled in isn't a name (the query's own group then fails to
/// compile, and says so).
pub fn fill_signal(
    group: &str,
    options: &crate::signal::SignalOptions,
    params: &Params,
) -> Option<(String, crate::signal::SignalOptions)> {
    let name = fill_params(group, params).filter(|n| is_name(n))?;
    let fill = |v: &Option<String>| match v {
        Some(v) => fill_params(v, params).map(Some),
        None => Some(None),
    };
    let per = fill(&options.per)?;
    let default = fill(&options.default)?;
    Some((name, crate::signal::SignalOptions { per, default, ..options.clone() }))
}

/// The names of the groups a query's text captures (`(?<name>…)`,
/// `(?P<name>…)`), read from the text as written: parameters in a name
/// (`drops_$cam`) stay as they are.
pub fn captured_groups(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, _) in text.match_indices("(?") {
        let rest = &text[i + 2..];
        let rest = rest.strip_prefix('P').unwrap_or(rest);
        let Some(rest) = rest.strip_prefix('<') else { continue };
        // `(?<=` and `(?<!` are look-behinds, not groups.
        let Some(end) = rest.find('>') else { continue };
        let name = &rest[..end];
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '{' | '}');
        if !name.is_empty() && name.chars().all(ok) && !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod expand_tests;
#[cfg(test)]
mod tests;
