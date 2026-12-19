//! Several sources as one, one after another (the owner, 2026-10-20: one
//! view of several files; [`super::merged`] interleaves them by time).
//!
//! Line `n` of the whole is line `n - start` of the part it falls in. Parts
//! with the same columns keep them, with every part's fields (plain text
//! with plain text, DLT with DLT, captures included: those add `net.*`
//! fields a `.dlt` file doesn't have). Messages of different protocols
//! (owner, 2026-11-08: DLT from one capture, a protocol definition's
//! messages from another) share the **mixed layout** of a capture holding
//! several protocols: columns `time`, `proto`, `info`, `payload`, and every
//! part's fields, a field a part doesn't have having no value there. Plain
//! text and JSON mix with nothing else. A `file` field (the part's file
//! name) is added, so `file == b.dlt` filters by file.
//!
//! The engine searches part by part ([`LogSource::parts`]), so each part
//! keeps its own fast path; a part's `View` answers with the whole's
//! fields, columns and line text, so `file` and `raw` read the same there.

use super::proto::{MIXED_COLUMNS, PROTO_FIELD, Records};
use super::schema::{SchemaMap, qualifier};
use super::{ColumnDef, LogSource};
use crate::event::{FieldDef, FieldId, FieldKind, FieldValue, Level};
use crate::{Error, LineNo, Result};
use std::borrow::Cow;

/// The field added to the parts' own.
pub const FILE_FIELD: &str = "file";

pub struct Concat {
    name: String,
    parts: Vec<Box<dyn LogSource>>,
    /// First line of each part in the whole.
    starts: Vec<LineNo>,
    /// File name of each part (the `file` field).
    files: Vec<String>,
    total: LineNo,
    schema: Vec<FieldDef>,
    /// Parts of different protocols, in the mixed layout.
    mixed: bool,
    /// Parts whose fields differ: [`Concat::fields`] maps them.
    mapped: bool,
    columns: Vec<ColumnDef>,
    /// Per part, its field for each of the whole's (`None`: it has none;
    /// the `file` field is the whole's own).
    fields: Vec<Vec<Option<FieldId>>>,
    /// Per part, whether its lines are rendered into the mixed layout
    /// (they have columns of their own, or are text).
    convert: Vec<bool>,
    /// Per part, whether it is text in the mixed layout: its line is the
    /// payload, after its own time and `TEXT`.
    text: Vec<bool>,
    /// Its own, not its address: a view read again may land where the
    /// last one was, and caches and the GUI tell them apart by it.
    data_id: usize,
}

/// What kind of source this is, for "same kind": columns and fields.
fn kind(s: &dyn LogSource) -> (Vec<&str>, Vec<(&str, FieldKind)>) {
    (
        s.columns().iter().map(|c| c.name.as_ref()).collect(),
        // Records' `outside` says how a file is split, not what it is: text
        // read as records sits beside text read as lines.
        s.schema()
            .iter()
            .filter(|f| f.name != super::records::OUTSIDE_FIELD)
            .map(|f| (f.name.as_ref(), f.kind))
            .collect(),
    )
}

/// Whether `s` holds messages of protocols (a `.dlt` file, a capture):
/// those mix in one view.
fn has_proto(s: &dyn LogSource) -> bool {
    !s.columns().is_empty() && s.schema().iter().any(|f| f.name == PROTO_FIELD.name)
}

/// Text (lines, records, JSON): no columns of its own.
fn is_text(s: &dyn LogSource) -> bool {
    s.columns().is_empty()
}

/// The `proto` of a text file's lines in the mixed layout.
pub const TEXT_PROTO: &str = "TEXT";

/// A readable kind for messages: plain text, text records, JSON, DLT, or
/// another table.
fn kind_name(s: &dyn LogSource) -> &'static str {
    match s.columns() {
        [] if s.format() == "JSON" => "JSON",
        [] if s.format().starts_with("text records") => "text records",
        [] => "plain text",
        c if c == super::dlt::COLUMNS => "DLT",
        _ => "a table of other columns",
    }
}

/// The last path component of a source's name.
fn file_name(name: &str) -> String {
    name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned()
}

/// The values of `file`: each name's shortest ending of whole path
/// components that no other file's name ends with, joined by `/`: a file's
/// name alone when it's unique, `ecu1/trace.dlt` beside `ecu2/trace.dlt`
/// (review 2026-11-09 R15).
fn short_names(names: &[&str]) -> Vec<String> {
    let comps: Vec<Vec<&str>> =
        names.iter().map(|n| n.split(['/', '\\']).filter(|c| !c.is_empty()).collect()).collect();
    let tail = |c: &[&str], k: usize| c[c.len().saturating_sub(k)..].join("/");
    comps
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut k = 1;
            // The same file twice has the same value.
            while k < c.len() && comps.iter().enumerate().any(|(j, o)| j != i && o != c && tail(o, k) == tail(c, k)) {
                k += 1;
            }
            tail(c, k)
        })
        .collect()
}

impl Concat {
    /// `parts` one after another. Errors if they aren't all of one kind.
    pub fn new(parts: Vec<Box<dyn LogSource>>) -> Result<Concat> {
        let Some(first) = parts.first() else { return Err(Error::Format("no files to open".into())) };
        let k = kind(first.as_ref());
        let differ = parts.iter().any(|p| kind(p.as_ref()) != k);
        // Only messages of protocols mix, and text with a time (its profile
        // gives it one) with them; text without one, or text of another
        // kind with text, doesn't.
        let with_proto = parts.iter().any(|p| has_proto(p.as_ref()));
        // Text that can join them: with a time, or without lines (nothing
        // to place: owner, 2026-11-15, a file without lines doesn't count).
        let joins = |p: &dyn LogSource| is_text(p) && (p.has_time() || p.line_count() == 0);
        if differ
            && with_proto
            && let Some(t) = parts.iter().find(|p| is_text(p.as_ref()) && !joins(p.as_ref()))
        {
            let other = parts.iter().find(|p| has_proto(p.as_ref())).expect("one has");
            return Err(Error::MixedKinds(format!(
                "{} has no time, so it can't share a view with {} ({}): a profile with a time rule gives it one",
                file_name(t.name()),
                file_name(other.name()),
                kind_name(other.as_ref())
            )));
        }
        let lone = parts.iter().position(|p| !has_proto(p.as_ref()) && !(with_proto && joins(p.as_ref())));
        if let (true, Some(i)) = (differ, lone) {
            let (first, k) = (&parts[i], kind(parts[i].as_ref()));
            let other = parts.iter().find(|p| kind(p.as_ref()) != k).expect("they differ");
            let (a, b) = (file_name(first.name()), file_name(other.name()));
            let (ka, kb) = (kind_name(first.as_ref()), kind_name(other.as_ref()));
            // Of one kind with other fields (JSON with other keys): say so
            // (review 2026-11-09, R17: "is JSON but … is JSON").
            return Err(Error::MixedKinds(if ka == kb {
                let what = if ka == "JSON" { "keys" } else { "fields" };
                format!(
                    "{a} and {b} are both {ka} but with other {what}: only files with the same {what} open as one view"
                )
            } else {
                format!("{a} is {ka} but {b} is {kb}: only files of one kind open as one view")
            }));
        }
        // Columns differ: the mixed layout. Only fields differ (a `.dlt`
        // file and a capture of DLT): the columns stay.
        let mixed = parts.iter().any(|p| p.columns() != first.columns());
        // The mixed layout puts `proto` first, so a part's field ids are
        // never the whole's there, even when every part has the same fields.
        let mapped = mixed || parts.iter().any(|p| p.schema() != first.schema());
        // As a capture of several protocols, `proto` first when mixed; then
        // each part's fields (the first part's keep their ids). One of a
        // name already there is the same field when its kind is the same;
        // of another kind, each is a field of its own named after its part's
        // protocol (`dlt.type`, `sens.type`; a part of several protocols,
        // or none, by its file: `input::schema`).
        let quals: Vec<String> = parts
            .iter()
            .map(|p| match p.info().protocols.as_slice() {
                [one] => qualifier(one),
                _ => {
                    let file = file_name(p.name());
                    qualifier(file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem))
                }
            })
            .collect();
        let lead: Vec<FieldDef> = if mixed { vec![PROTO_FIELD] } else { Vec::new() };
        let schemas: Vec<(String, &[FieldDef])> =
            parts.iter().zip(&quals).map(|(p, q)| (q.clone(), p.schema())).collect();
        let map = SchemaMap::new(&lead, &schemas, &[]);
        let fields = parts.iter().zip(&quals).map(|(p, q)| map.ids(q, p.schema())).collect();
        let mut schema = map.schema;
        // In the mixed layout already (a capture of several protocols): by
        // the columns' names, whatever their widths.
        let laid_out =
            |p: &dyn LogSource| p.columns().iter().map(|c| &c.name).eq(MIXED_COLUMNS.iter().map(|c| &c.name));
        let convert = parts.iter().map(|p| mixed && !laid_out(p.as_ref())).collect();
        let text: Vec<bool> = parts.iter().map(|p| mixed && is_text(p.as_ref())).collect();
        let columns = if mixed { MIXED_COLUMNS.to_vec() } else { first.columns().to_vec() };
        schema.push(FieldDef::new(FILE_FIELD, FieldKind::Str, false));
        let (mut starts, mut total) = (Vec::with_capacity(parts.len()), 0);
        for p in &parts {
            starts.push(total);
            total += p.line_count();
        }
        let files = short_names(&parts.iter().map(|p| p.name()).collect::<Vec<_>>());
        let name = parts.iter().map(|p| p.name()).collect::<Vec<_>>().join(" + ");
        let data_id = super::new_data_id();
        let mut whole = Concat {
            name,
            parts,
            starts,
            files,
            total,
            schema,
            mixed,
            mapped,
            columns,
            fields,
            convert,
            text,
            data_id,
        };
        whole.size_info();
        Ok(whole)
    }

    /// The mixed layout's `info` as wide as its rows need (2026-12-03: it
    /// was 46 characters beside a DLT's ~25, empty for text): the
    /// widest in a sample of each converted part's rows, at most
    /// [`MIXED_COLUMNS`]' (room for any protocol), which a part mixed
    /// already keeps; a text part has none.
    fn size_info(&mut self) {
        /// Rows sampled per part, spread over it.
        const SAMPLE: u64 = 256;
        if !self.mixed {
            return;
        }
        let most = MIXED_COLUMNS[2].width;
        let mut w = MIXED_COLUMNS[2].name.len() as u16;
        for k in 0..self.parts.len() {
            if !self.convert[k] {
                w = most;
            }
            if w >= most {
                break;
            }
            if self.text[k] {
                continue;
            }
            let n = self.parts[k].line_count();
            let step = (n / SAMPLE).max(1);
            for l in (0..n).step_by(step as usize).take(SAMPLE as usize) {
                if let Some(row) = self.part_bytes(k, l) {
                    let row = String::from_utf8_lossy(&row);
                    let info = row.split('\t').nth(2).unwrap_or_default().chars().count();
                    w = w.max(info.min(most as usize) as u16);
                }
            }
        }
        self.columns[2].width = w;
    }

    /// Whether parts of different protocols share the mixed layout.
    pub fn is_mixed(&self) -> bool {
        self.mixed
    }

    /// Part `k`'s line `l` as the whole shows it: in the mixed layout, its
    /// protocol's cells before the payload become `info`, as in a capture
    /// of several protocols.
    fn part_bytes(&self, k: usize, l: LineNo) -> Option<Cow<'_, [u8]>> {
        let own = self.parts[k].line_bytes(l)?;
        if !self.convert[k] {
            return Some(own);
        }
        if self.text[k] {
            // Its own time only: a line carrying the one before it shows none.
            let mut out = self.text_time(k, l).into_bytes();
            out.extend_from_slice(b"\t");
            out.extend_from_slice(TEXT_PROTO.as_bytes());
            out.extend_from_slice(b"\t\t");
            // One row: a record's line breaks as spaces (the line window
            // keeps them).
            out.extend(own.iter().map(|&b| if b == b'\n' || b == b'\r' { b' ' } else { b }));
            return Some(Cow::Owned(out));
        }
        let own = String::from_utf8_lossy(&own);
        let (time, rest) = own.split_once('\t').unwrap_or((&own, ""));
        let (info, payload) = Records::mixed_cells(rest);
        let mut out = Vec::with_capacity(own.len() + 8);
        out.extend_from_slice(time.as_bytes());
        out.push(b'\t');
        out.extend_from_slice(&self.proto_of(k, l));
        out.push(b'\t');
        out.extend_from_slice(info.as_bytes());
        out.push(b'\t');
        out.extend_from_slice(payload.as_bytes());
        Some(Cow::Owned(out))
    }

    /// Part `k`'s line `l` as queries see `raw`: the part's own, whatever
    /// its kind, so a file's line is the same alone and in any view (owner,
    /// 2026-12-01, R6, for text; 2026-12-03, for every kind: a DLT row was
    /// the mixed row beside a text log). The mixed row is for display.
    fn part_raw(&self, k: usize, l: LineNo) -> Option<Cow<'_, [u8]>> {
        self.parts[k].raw_bytes(l)
    }

    /// Part `k`'s detailed line, in the mixed layout when it needs one.
    fn part_detail(&self, k: usize, l: LineNo) -> Option<Vec<String>> {
        let mut cells = self.parts[k].line_detail(l)?;
        if self.text[k] {
            let text = cells.join("\t");
            return Some(vec![self.text_time(k, l), TEXT_PROTO.into(), String::new(), text]);
        }
        if !self.convert[k] || cells.is_empty() {
            return Some(cells);
        }
        let time = cells.remove(0);
        let payload = cells.pop().unwrap_or_default();
        let info = cells.into_iter().filter(|c| !c.is_empty()).collect::<Vec<_>>().join(" ");
        Some(vec![time, String::from_utf8_lossy(&self.proto_of(k, l)).into_owned(), info, payload])
    }

    /// A text part's time cell: its line's own time.
    fn text_time(&self, k: usize, l: LineNo) -> String {
        self.parts[k].own_time(l).map_or_else(String::new, |t| crate::time::format_time(t, 6))
    }

    /// The level of part `k`'s line `l`: a text part's from its own line,
    /// not from the row the mixed layout makes of it.
    fn part_level(&self, k: usize, l: LineNo) -> Option<Option<Level>> {
        match self.parts[k].supplied_level(l) {
            None if self.text[k] => Some(crate::event::detect_level(&self.parts[k].line_bytes(l)?)),
            s => s,
        }
    }

    /// The protocol of part `k`'s line `l` (its `proto` field).
    fn proto_of(&self, k: usize, l: LineNo) -> Vec<u8> {
        if self.text[k] {
            return TEXT_PROTO.as_bytes().to_vec();
        }
        let p = self.parts[k].schema().iter().position(|d| d.name == PROTO_FIELD.name);
        match p.and_then(|p| self.parts[k].field(l, p)) {
            Some(FieldValue::Str(s)) => s.into_owned(),
            _ => Vec::new(),
        }
    }

    /// Part `k`'s value of the whole's field `id`.
    fn part_field(&self, k: usize, l: LineNo, id: FieldId) -> Option<FieldValue<'_>> {
        if id == self.file_id() {
            return Some(FieldValue::Str(self.files[k].as_bytes().into()));
        }
        if self.text[k] && self.mixed && id == 0 {
            // `proto` comes first in the mixed layout.
            return Some(FieldValue::Str(TEXT_PROTO.as_bytes().into()));
        }
        if self.text[k] && self.mixed && self.schema.get(id).is_some_and(|d| d.name == "payload") {
            // The payload column shows the line: so does `payload` (R6).
            return self.parts[k].raw_bytes(l).map(FieldValue::Str);
        }
        if !self.mapped {
            // One kind: the parts' fields are the whole's.
            return self.parts[k].field(l, id);
        }
        self.parts[k].field(l, self.fields[k].get(id).copied().flatten()?)
    }

    /// The part `line` falls in, and its line there.
    fn locate(&self, line: LineNo) -> Option<(usize, LineNo)> {
        if line >= self.total {
            return None;
        }
        let k = self.starts.partition_point(|&s| s <= line) - 1;
        Some((k, line - self.starts[k]))
    }

    fn file_id(&self) -> FieldId {
        self.schema.len() - 1
    }
}

impl LogSource for Concat {
    fn data_id(&self) -> usize {
        self.data_id
    }

    /// Its parts': protocols each once, notes with the file they're about.
    fn info(&self) -> super::SourceInfo {
        let mut out = super::SourceInfo::default();
        for ((p, file), &first) in self.parts.iter().zip(&self.files).zip(&self.starts) {
            let i = p.info();
            for proto in i.protocols {
                if !out.protocols.iter().any(|o| o.eq_ignore_ascii_case(&proto)) {
                    out.protocols.push(proto);
                }
            }
            out.notes.extend(i.notes.into_iter().map(|n| format!("{file}: {n}")));
            out.no_sender += i.no_sender;
            // Skips on the view's lines, with their file.
            let mapped = i.skips.iter().map(|s| super::Skip {
                line: s.line.map(|l| l + first),
                file: file.clone(),
                ..s.clone()
            });
            std::sync::Arc::make_mut(&mut out.skips).extend(mapped);
            out.skips_more += i.skips_more;
            out.about.extend(i.about.into_iter().map(|a| format!("{file}: {a}")));
            let own = if p.has_time() { "the file's own" } else { "none" };
            let reading = if i.reading.is_empty() {
                vec![super::timed::FileReading { time: own.into(), ..Default::default() }]
            } else {
                i.reading
            };
            out.reading.extend(reading.into_iter().map(|r| super::timed::FileReading { file: file.clone(), ..r }));
        }
        if self.text.iter().any(|&t| t) {
            out.protocols.push(TEXT_PROTO.into());
        }
        out.files = self.files.clone();
        out
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn line_count(&self) -> LineNo {
        self.total
    }

    fn line_bytes(&self, line: LineNo) -> Option<Cow<'_, [u8]>> {
        let (k, l) = self.locate(line)?;
        self.part_bytes(k, l)
    }

    fn raw_bytes(&self, line: LineNo) -> Option<Cow<'_, [u8]>> {
        let (k, l) = self.locate(line)?;
        self.part_raw(k, l)
    }

    fn line_detail(&self, line: LineNo) -> Option<Vec<String>> {
        let (k, l) = self.locate(line)?;
        self.part_detail(k, l)
    }

    fn file_line(&self, line: LineNo) -> Option<LineNo> {
        let (k, l) = self.locate(line)?;
        self.parts[k].file_line(l)
    }

    fn paired(&self, line: LineNo) -> Option<LineNo> {
        let (k, l) = self.locate(line)?;
        Some(self.starts[k] + self.parts[k].paired(l)?)
    }

    fn line_in_file(&self, line: LineNo) -> LineNo {
        match self.locate(line) {
            Some((k, l)) => self.parts[k].line_in_file(l),
            None => line,
        }
    }

    fn size_bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.size_bytes()).sum()
    }

    fn index_memory_bytes(&self) -> usize {
        self.parts.iter().map(|p| p.index_memory_bytes()).sum::<usize>() + self.starts.capacity() * 8
    }

    fn format(&self) -> String {
        let mut formats: Vec<String> = Vec::new();
        for f in self.parts.iter().map(|p| p.format()) {
            if !formats.contains(&f) {
                formats.push(f);
            }
        }
        formats.join(" + ")
    }

    fn columns(&self) -> &[ColumnDef] {
        &self.columns
    }

    fn schema(&self) -> &[FieldDef] {
        &self.schema
    }

    fn field(&self, line: LineNo, id: FieldId) -> Option<FieldValue<'_>> {
        let (k, l) = self.locate(line)?;
        self.part_field(k, l, id)
    }

    fn supplied_level(&self, line: LineNo) -> Option<Option<Level>> {
        let (k, l) = self.locate(line)?;
        self.part_level(k, l)
    }

    fn time(&self, line: LineNo) -> Option<f64> {
        let (k, l) = self.locate(line)?;
        self.parts[k].time(l)
    }

    fn own_time(&self, line: LineNo) -> Option<f64> {
        let (k, l) = self.locate(line)?;
        self.parts[k].own_time(l)
    }

    /// Any of its files has times.
    fn has_time(&self) -> bool {
        self.parts.iter().any(|p| p.has_time())
    }

    fn argument(&self, line: LineNo, index: usize) -> Option<crate::signal::SignalValue> {
        let (k, l) = self.locate(line)?;
        self.parts[k].argument(l, index)
    }

    fn uptime(&self, line: LineNo) -> Option<f64> {
        let (k, l) = self.locate(line)?;
        self.parts[k].uptime(l)
    }

    fn parts(&self) -> Option<Vec<super::Part<'_>>> {
        Some(
            (0..self.parts.len())
                .map(|k| super::Part { first: self.starts[k], source: Box::new(View { whole: self, k }) })
                .collect(),
        )
    }

    fn part_files(&self) -> Vec<(LineNo, LineNo)> {
        self.starts.iter().zip(&self.parts).map(|(&s, p)| (s, p.line_count())).collect()
    }
}

/// Part `k` of a [`Concat`] as a source of its own, with the whole's fields
/// (so `file` is answered) and the part's buffer (so the fast path stays).
struct View<'a> {
    whole: &'a Concat,
    k: usize,
}

impl View<'_> {
    fn part(&self) -> &dyn LogSource {
        self.whole.parts[self.k].as_ref()
    }
}

impl LogSource for View<'_> {
    fn name(&self) -> &str {
        self.part().name()
    }

    fn line_count(&self) -> LineNo {
        self.part().line_count()
    }

    fn info(&self) -> super::SourceInfo {
        self.part().info()
    }

    fn anchor(&self, line: LineNo) -> Option<super::Anchor> {
        self.part().anchor(line)
    }

    fn lines_at(&self, offsets: &[u64]) -> Vec<Option<LineNo>> {
        self.part().lines_at(offsets)
    }

    // A bookmark made while the file was read as lines finds its record
    // (review 2026-11-29, R2: lost, it landed in the next file).
    fn line_holding(&self, anchor: &super::Anchor) -> Option<LineNo> {
        self.part().line_holding(anchor)
    }

    fn line_bytes(&self, line: LineNo) -> Option<Cow<'_, [u8]>> {
        self.whole.part_bytes(self.k, line)
    }

    fn raw_bytes(&self, line: LineNo) -> Option<Cow<'_, [u8]>> {
        self.whole.part_raw(self.k, line)
    }

    fn line_detail(&self, line: LineNo) -> Option<Vec<String>> {
        self.whole.part_detail(self.k, line)
    }

    fn file_line(&self, line: LineNo) -> Option<LineNo> {
        self.whole.parts[self.k].file_line(line)
    }

    fn paired(&self, line: LineNo) -> Option<LineNo> {
        self.whole.parts[self.k].paired(line)
    }

    fn line_in_file(&self, line: LineNo) -> LineNo {
        self.whole.parts[self.k].line_in_file(line)
    }

    fn columns(&self) -> &[ColumnDef] {
        &self.whole.columns
    }

    fn schema(&self) -> &[FieldDef] {
        &self.whole.schema
    }

    fn field(&self, line: LineNo, id: FieldId) -> Option<FieldValue<'_>> {
        self.whole.part_field(self.k, line, id)
    }

    fn supplied_level(&self, line: LineNo) -> Option<Option<Level>> {
        self.whole.part_level(self.k, line)
    }

    fn time(&self, line: LineNo) -> Option<f64> {
        self.part().time(line)
    }

    fn own_time(&self, line: LineNo) -> Option<f64> {
        self.part().own_time(line)
    }

    fn has_time(&self) -> bool {
        self.part().has_time()
    }

    fn argument(&self, line: LineNo, index: usize) -> Option<crate::signal::SignalValue> {
        self.part().argument(line, index)
    }

    fn uptime(&self, line: LineNo) -> Option<f64> {
        self.part().uptime(line)
    }

    // A part's `raw` is its own bytes in the mixed layout too (R6), so its
    // bytes are what the fast path scans.
    fn contiguous(&self) -> Option<&[u8]> {
        self.part().contiguous()
    }

    fn line_of_offset(&self, offset: u64) -> LineNo {
        self.part().line_of_offset(offset)
    }

    fn line_start(&self, line: LineNo) -> u64 {
        self.part().line_start(line)
    }

    fn data_id(&self) -> usize {
        self.part().data_id()
    }
}

/// Open `paths` as one source: one file as itself, several one after
/// another (the same kind only).
pub fn open_many(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    progress: &crate::Progress,
) -> Result<Box<dyn LogSource>> {
    let mut parts = open_all(paths, options, progress)?;
    if parts.len() == 1 {
        return Ok(parts.pop().expect("one"));
    }
    Ok(Box::new(Concat::new(parts)?))
}

/// Open `paths` at once (review 2026-11-14, P7; review 2026-11-09, R18),
/// each a part of `progress` by its size; the first error in the given
/// order, if any.
fn open_all(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    progress: &crate::Progress,
) -> Result<Vec<Box<dyn LogSource>>> {
    use rayon::prelude::*;
    if let [one] = paths {
        return super::open_with(one, options, progress).map_err(|e| Error::opening(one, e)).map(|s| vec![s]);
    }
    let parts: Vec<_> =
        paths.iter().map(|p| progress.part(std::fs::metadata(p).map_or(1, |m| m.len().max(1)))).collect();
    let opened: Vec<Result<Box<dyn LogSource>>> = paths
        .par_iter()
        .zip(&parts)
        .map(|(p, part)| super::open_with(p, options, part).map_err(|e| Error::opening(p, e)))
        .collect();
    progress.end_parts();
    opened.into_iter().collect()
}

/// Open `paths` as one view, as nerka opens files given together: one
/// file as it is; several that know their times in the order they start
/// ([`open_many_by_time`]), their lines interleaved by time with `merge`
/// ([`open_merged_by_time`]). Returns the view and its files in its order.
pub fn open_view(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    merge: bool,
    progress: &crate::Progress,
) -> Result<(Box<dyn LogSource>, Vec<std::path::PathBuf>)> {
    match paths {
        [one] => Ok((open_all(paths, options, progress)?.pop().expect("one"), vec![one.clone()])),
        _ if merge => open_merged_by_time(paths, options, progress),
        _ => open_many_by_time(paths, options, progress),
    }
}

/// Like [`open_many`], but files that know their lines' times (DLT,
/// captures) are put in the order they start: by the first time each
/// holds. If any file has no time (a text log), the given order stays.
/// Returns the paths in the order used.
pub fn open_many_by_time(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    progress: &crate::Progress,
) -> Result<(Box<dyn LogSource>, Vec<std::path::PathBuf>)> {
    let (mut sources, paths, _) = open_sorted(paths, options, progress)?;
    let source = if sources.len() == 1 { sources.pop().expect("one") } else { Box::new(Concat::new(sources)?) };
    Ok((source, paths))
}

/// Like [`open_many_by_time`], with the files' lines sorted by time
/// ([`super::merged::Merged`]) when there are several and each knows its
/// lines' times; otherwise as `open_many_by_time` opens them.
pub fn open_merged_by_time(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    progress: &crate::Progress,
) -> Result<(Box<dyn LogSource>, Vec<std::path::PathBuf>)> {
    let (mut sources, paths, timed) = open_sorted(paths, options, progress)?;
    let source: Box<dyn LogSource> = match sources.len() {
        1 => sources.pop().expect("one"),
        _ if timed => Box::new(super::merged::Merged::new(Concat::new(sources)?, progress)?),
        _ => Box::new(Concat::new(sources)?),
    };
    Ok((source, paths))
}

/// Opened files, their paths in that order, and whether every file
/// knows its times.
type Sorted = (Vec<Box<dyn LogSource>>, Vec<std::path::PathBuf>, bool);

/// Open `paths`, in the order they start when every file knows its
/// times (then `true`), else as given.
fn open_sorted(
    paths: &[std::path::PathBuf],
    options: &super::OpenOptions,
    progress: &crate::Progress,
) -> Result<Sorted> {
    let mut parts: Vec<_> = paths.iter().cloned().zip(open_all(paths, options, progress)?).collect();
    // A file without lines has nothing to place: it goes last.
    let starts: Option<Vec<f64>> = parts
        .iter()
        .map(|(_, s)| if s.line_count() == 0 { Some(f64::INFINITY) } else { start_time(s.as_ref()) })
        .collect();
    let timed = starts.is_some();
    if let Some(starts) = starts {
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by(|&a, &b| starts[a].total_cmp(&starts[b])); // stable: ties keep their order
        let mut slots: Vec<Option<_>> = parts.into_iter().map(Some).collect();
        parts = order.iter().map(|&i| slots[i].take().expect("a permutation")).collect();
    }
    let paths = parts.iter().map(|(p, _)| p.clone()).collect();
    Ok((parts.into_iter().map(|(_, s)| s).collect(), paths, timed))
}

/// The first time a source holds, if it knows its lines' times: the first
/// line with one (owner, 2026-11-15: looking at the first 1000 lines only,
/// a capture whose first messages had no time kept a whole view from
/// being merged).
pub fn start_time(s: &dyn LogSource) -> Option<f64> {
    if !s.has_time() {
        return None;
    }
    (0..s.line_count()).find_map(|l| s.time(l))
}

/// The files of `parts` (names) that have lines but no times: they keep
/// the view from being merged by time. A file without lines doesn't.
pub fn without_times<'a>(parts: impl IntoIterator<Item = (&'a str, &'a dyn LogSource)>) -> Vec<String> {
    parts
        .into_iter()
        .filter(|(_, s)| s.line_count() > 0 && start_time(*s).is_none())
        .map(|(n, _)| n.to_owned())
        .collect()
}

#[cfg(test)]
mod tests;
