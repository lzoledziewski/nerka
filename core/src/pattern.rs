//! Pattern detection (experimental): lines grouped by the message they
//! print, whatever values they carry, and the values a message's varying
//! parts take: a **state** (`gear={D|P|N}`, `OTA {downloading|done}`) is a
//! part with a few values that repeat.
//!
//! `connection established peer=10.0.3.7` and `connection established
//! peer=10.0.9.12` are one pattern, `connection established peer=<*>`. Each
//! pattern has its count, its first and last line, its slots (the varying
//! parts) with their values, and an NFD query that finds its lines, so a
//! pattern becomes a filter like any other.
//!
//! In two stages:
//!
//! 1. **Lines → templates** (Drain, He et al. 2017; parallel, per chunk of
//!    lines): a message is split at white space; the parts of a token
//!    holding a digit (numbers, hex, times, addresses) are masked. Messages
//!    of the same field values (DLT `apid`, …), token count and first
//!    literal token are compared token by
//!    token (a token that is only a masked value doesn't count, nor a header
//!    or footer of the context: `Sample`, `Group`); one at least
//!    [`Settings::similarity`] like a template, and new in one token
//!    at most, joins it, its differing tokens becoming slots, else it starts
//!    one. The chunks' templates are merged the same way.
//! 2. **Templates → patterns** (on templates, not lines, so the cost doesn't
//!    grow with the file): templates are split finer, into atoms by
//!    character class (a run of letters, digits and `_`; any other
//!    character; a masked value), and aligned pairwise by longest common
//!    subsequence (as Spell does with tokens), so a varying part can sit
//!    anywhere, inside a token (`gear=D`, `gear=P`), first (`RUNNING state
//!    entered`), or span different lengths (`throttling engaged at <*> C`,
//!    `throttling released`). Two templates join when they share enough
//!    words (`accept`) and no field (`apid`) tells them apart; the parts
//!    where they differ become a slot holding both sides' values. A merge
//!    makes one new slot at most: two at once would change together (two
//!    messages), and join only once a third shows them apart, in a later
//!    pass if need be.
//!
//! Finally, what all of a slot's values begin or end with moves out of the
//! slot (`{gear=D|gear=P}` → `gear={D|P}`).
//!
//! [`compare()`] groups two sets of lines (two files, or two filters' lines)
//! together, so a pattern is the same on both sides, and counts each side;
//! [`differences`] ranks what changed between them: patterns and, inside a
//! pattern, its slots' values (`undervoltage` in B only, while
//! `{voltage=|undervoltage}` merged with the measurement holds steady).
//!
//! The message is a field's text (DLT: `payload`) or the line. Cheap text
//! fields (DLT `ecu`, `apid`, `ctid`) with one value on every line of a
//! pattern, where patterns differ in it, go into its query too.
//!
//! The settings (how alike, how many new slots, …) and rules scoped by
//! those fields (`apid == NAV: keep Elapsed`) are a [`PatternConfig`]
//! ([`PatternOptions::config`]), one global file the user can edit:
//! `config.rs`.

use crate::event::{FieldId, FieldKind, FieldValue};
use crate::input::LogSource;
use crate::{Error, LineNo, Progress, Result};
use rayon::prelude::*;
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod config;
use config::Local;
pub use config::{Action, PatternConfig, Rule, Scope, Setting, Settings};

mod compare;
mod drain;
mod family;
mod group;
mod model;
#[cfg(test)]
mod tests;
mod token;

pub use compare::{Change, Difference, Listed, MIN_SCORE, Rows, differences};
pub use family::explain;
pub use model::{LibraryQuery, Pattern, PatternStats, Patterns, Piece, Sides, Slot, SlotValue, Tally};

use drain::*;
use family::*;
use group::*;
use model::*;
use token::*;

// Markers inside texts (private-use characters, so text can't hold them by
// accident): a masked value, a whole slot, white space or none.
const MASK: char = '\u{E000}';
const MASK_STR: &str = "\u{E000}";
const ANY: char = '\u{E001}';
const EITHER: char = '\u{E002}';
/// A run of hex bytes, one value ([`masked_words`]): shown as `<*>`, its
/// regex the bytes.
const BYTES: char = '\u{E004}';
const BYTES_STR: &str = "\u{E004}";
/// The rest of a message past [`MAX_TOKENS`].
const REST: char = '\u{E003}';
const REST_STR: &str = "\u{E003}";
/// A value not known ([`SlotValue::value`]).
pub const NOT_READ: &str = "(not read)";
/// Lines grouped per task. Stage 1's templates depend on the lines a
/// chunk holds, so a message can be cut differently on each side of a
/// chunk's end: fewer, larger chunks give fewer such splits (LogHub
/// OpenStack, 137 K lines: one chunk, no pattern split at line 65 553; the
/// 1 GiB `big.log` and `big.dlt` the same patterns in the same time), but a
/// log of many kinds of messages in one context runs slower (LogHub BGL,
/// 4.7 M lines: 3.8 s at 64 K, 5.3 s here). To be a setting
/// (`docs/dev/patterns.md`).
const CHUNK: usize = 256 * 1024;
/// Values a slot keeps.
pub const MAX_VALUES: usize = 16;
/// Tokens of a message looked at; the rest is one token, [`REST`].
const MAX_TOKENS: usize = 64;
/// Templates per chunk of lines (stage 1), and in all; past that, a line
/// fitting none goes to the catch-all of its token count ([`Pattern::unsorted`]):
/// lines that hardly repeat (binary read as text) cost neither time nor
/// memory per line.
const MAX_PER_CHUNK: usize = 8192;
const MAX_TEMPLATES: usize = 65536;
/// Templates per group (fields, token count, first literal token), so a
/// line isn't compared with more.
const MAX_GROUP: usize = 256;
/// Templates aligned (stage 2), most lines first; the rest stay as they are.
const MAX_MERGE: usize = 10_000;
/// Passes of stage 2 at most (the later ones over the patterns kept apart).
const MAX_PASSES: usize = 4;
/// Templates of more atoms aren't aligned (stage 2).
const MAX_ATOMS: usize = 256;
/// Patterns a template is aligned with, at most (stage 2).
const CANDIDATES: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct PatternOptions {
    /// The field whose text is grouped; `None`: `payload` if the source has
    /// it, else the line (`raw`).
    pub field: Option<String>,
    /// Keep each pattern's lines ([`Pattern::lines`]): 8 bytes a line.
    pub lines: bool,
    /// Settings and rules ([`PatternConfig`]).
    pub config: PatternConfig,
}

/// Lines to group: a source's, or only `lines` (ascending) of it.
#[derive(Clone, Copy)]
pub struct Set<'a> {
    pub source: &'a dyn LogSource,
    pub lines: Option<&'a [LineNo]>,
}

/// The fields that say what kind of lines a source holds: how its text is
/// read (`profile`), the protocol of its messages (`proto`: DLT, SOMEIP, …).
pub const KIND_FIELDS: [&str; 2] = ["profile", "proto"];

/// Lines [`kind_scope`] looks at, at most, spread over the source.
const KIND_SAMPLE: u64 = 4096;

/// Each of [`KIND_FIELDS`] the source has, with its value where every line
/// looked at has that one: the scope a rule tuned on this source starts
/// with, so it isn't applied to other kinds of files (`profile ==
/// sail_log`, `proto == DLT`; a scope's field a source hasn't never
/// matches). Lines looked at: up to 4 096, spread evenly, and the
/// last.
pub fn kind_scope(source: &dyn LogSource) -> Vec<(String, String)> {
    let n = source.line_count();
    if n == 0 {
        return Vec::new();
    }
    let step = n.div_ceil(KIND_SAMPLE).max(1);
    let lines: Vec<LineNo> = (0..n).step_by(step as usize).chain(std::iter::once(n - 1)).collect();
    let schema = source.schema();
    KIND_FIELDS
        .iter()
        .filter_map(|&name| {
            let id = schema.iter().position(|d| d.name == name)? as FieldId;
            let value = |line: LineNo| match source.field(line, id) {
                Some(FieldValue::Str(b)) => Some(String::from_utf8_lossy(&b).into_owned()),
                _ => None,
            };
            let first = value(lines[0]).filter(|v| !v.is_empty())?;
            lines[1..].iter().all(|&l| value(l).as_deref() == Some(first.as_str())).then(|| (name.to_owned(), first))
        })
        .collect()
}

/// Group the lines of `source` (or only `lines`, ascending) into patterns.
pub fn detect(
    source: &dyn LogSource,
    lines: Option<&[LineNo]>,
    options: &PatternOptions,
    progress: &Progress,
) -> Result<Patterns> {
    group(&[Set { source, lines }], options, progress)
}

/// Group sets `a` and `b` together, so a pattern is the same on both sides,
/// counting each side's lines ([`Pattern::sides`], [`SlotValue::sides`]);
/// [`differences`] ranks what changed.
pub fn compare(a: Set, b: Set, options: &PatternOptions, progress: &Progress) -> Result<Patterns> {
    group(&[a, b], options, progress)
}
