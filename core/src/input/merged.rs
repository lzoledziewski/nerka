//! Several files' lines in time order: a [`Concat`]'s lines sorted by time
//! ([`Merged::new`], ties in the files' order); or
//! one source's lines sorted by time ([`Merged::sorted`], [`sort_by_time`]).
//!
//! Rows are the concatenation's lines in another order, so the engine
//! scans the concatenation (each file on its fast path) and maps the hits
//! ([`LogSource::reordered`]). Queries that depend on row numbers (signals,
//! whose state follows the rows across files, and `bookmark`) are
//! evaluated on the rows. 16 bytes per line: both directions of the map.

use super::concat::Concat;
use super::{Anchor, ColumnDef, LogSource, Reorder};
use crate::event::{FieldDef, FieldId, FieldValue, Level};
use crate::{Error, LineNo, Progress, Result};
use rayon::prelude::*;
use std::borrow::Cow;

pub struct Merged {
    name: String,
    inner: Box<dyn LogSource>,
    /// One source sorted ([`Merged::sorted`]), else several files' lines.
    sorted: bool,
    /// Row -> line of `inner`.
    line_of: Vec<LineNo>,
    /// Line of `inner` -> row.
    row_of: Vec<LineNo>,
    data_id: usize,
}

impl Merged {
    /// `inner`'s files' lines sorted by their times (owner, 2026-11-15: in
    /// `@time` order; it kept each file's own order where its times went
    /// back, and real captures, an MF4 read group by group, weren't
    /// sorted). A stable sort: lines of one time in the order of the files
    /// as given, then each file's order. A line without a time goes with
    /// the line before it in its file; lines before a file's first time go
    /// first.
    pub fn new(inner: Concat, progress: &Progress) -> Result<Merged> {
        let parts = inner.part_files();
        let total = inner.line_count();
        progress.set_total(total);
        // Each line's time, read in parallel (a text file's are read from
        // its lines), then carried down each file.
        const CHUNK: LineNo = 65_536;
        let mut times: Vec<f64> = vec![f64::NAN; total as usize];
        times.par_chunks_mut(CHUNK as usize).enumerate().try_for_each(|(c, out)| {
            if progress.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let from = c as LineNo * CHUNK;
            for (i, t) in out.iter_mut().enumerate() {
                *t = inner.time(from + i as LineNo).unwrap_or(f64::NAN);
            }
            progress.add(out.len() as LineNo);
            Ok(())
        })?;
        for &(first, n) in &parts {
            let mut last = f64::NEG_INFINITY;
            for t in &mut times[first as usize..(first + n) as usize] {
                if t.is_nan() {
                    *t = last;
                } else {
                    last = *t;
                }
            }
        }
        // The concatenation's order breaks ties: the files as given, then
        // their lines. Stable, in parallel, quick on runs already in order.
        let mut line_of: Vec<LineNo> = (0..total).collect();
        line_of.par_sort_by(|&a, &b| times[a as usize].total_cmp(&times[b as usize]));
        Ok(Self::of(Box::new(inner), line_of, false))
    }

    /// `inner`'s lines sorted by their times, lines of the same time in
    /// their order (a stable sort). A line without a time goes with the
    /// line before it; lines before the first time go first, as
    /// [`Merged::new`] does for several files.
    pub fn sorted(inner: Box<dyn LogSource>, progress: &Progress) -> Result<Merged> {
        let total = inner.line_count();
        progress.set_total(total);
        let mut times = Vec::with_capacity(total as usize);
        let mut last = f64::NEG_INFINITY;
        for l in 0..total {
            if l % 65_536 == 0 && progress.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if let Some(x) = inner.time(l) {
                last = x;
            }
            times.push(last);
        }
        progress.add(total);
        let mut line_of: Vec<LineNo> = (0..total).collect();
        // Stable, and quick on runs already in order (most of a log).
        line_of.sort_by(|&a, &b| times[a as usize].total_cmp(&times[b as usize]));
        Ok(Self::of(inner, line_of, true))
    }

    fn of(inner: Box<dyn LogSource>, line_of: Vec<LineNo>, sorted: bool) -> Merged {
        let mut row_of = vec![0; line_of.len()];
        for (row, &line) in line_of.iter().enumerate() {
            row_of[line as usize] = row as LineNo;
        }
        let name = inner.name().to_owned();
        Merged { name, inner, sorted, line_of, row_of, data_id: super::new_data_id() }
    }

    fn line(&self, row: LineNo) -> Option<LineNo> {
        self.line_of.get(row as usize).copied()
    }
}

impl LogSource for Merged {
    fn name(&self) -> &str {
        &self.name
    }

    fn info(&self) -> super::SourceInfo {
        let mut info = self.inner.info();
        // Skips on the rows their next lines are on now (sorted by time:
        // the list stays in file order).
        let skips: Vec<super::Skip> = (info.skips.iter())
            .map(|s| super::Skip {
                line: s.line.and_then(|l| self.row_of.get(usize::try_from(l).ok()?).copied()),
                ..s.clone()
            })
            .collect();
        info.skips = std::sync::Arc::new(skips);
        info
    }

    fn line_count(&self) -> LineNo {
        self.line_of.len() as LineNo
    }

    fn line_bytes(&self, row: LineNo) -> Option<Cow<'_, [u8]>> {
        self.inner.line_bytes(self.line(row)?)
    }

    fn raw_bytes(&self, row: LineNo) -> Option<Cow<'_, [u8]>> {
        self.inner.raw_bytes(self.line(row)?)
    }

    fn line_detail(&self, row: LineNo) -> Option<Vec<String>> {
        self.inner.line_detail(self.line(row)?)
    }

    fn size_bytes(&self) -> u64 {
        self.inner.size_bytes()
    }

    fn index_memory_bytes(&self) -> usize {
        self.inner.index_memory_bytes() + (self.line_of.capacity() + self.row_of.capacity()) * 8
    }

    fn format(&self) -> String {
        let how = if self.sorted { "sorted" } else { "merged" };
        format!("{}, {how} by time", self.inner.format())
    }

    fn columns(&self) -> &[ColumnDef] {
        self.inner.columns()
    }

    fn schema(&self) -> &[FieldDef] {
        self.inner.schema()
    }

    fn field(&self, row: LineNo, id: FieldId) -> Option<FieldValue<'_>> {
        self.inner.field(self.line(row)?, id)
    }

    fn supplied_level(&self, row: LineNo) -> Option<Option<Level>> {
        self.inner.supplied_level(self.line(row)?)
    }

    fn time(&self, row: LineNo) -> Option<f64> {
        self.inner.time(self.line(row)?)
    }

    fn own_time(&self, row: LineNo) -> Option<f64> {
        self.inner.own_time(self.line(row)?)
    }

    fn has_time(&self) -> bool {
        self.inner.has_time()
    }

    fn argument(&self, row: LineNo, index: usize) -> Option<crate::signal::SignalValue> {
        self.inner.argument(self.line(row)?, index)
    }

    fn uptime(&self, row: LineNo) -> Option<f64> {
        self.inner.uptime(self.line(row)?)
    }

    /// Bookmarks are kept per file: see [`Self::reordered`].
    fn anchor(&self, row: LineNo) -> Option<Anchor> {
        self.inner.anchor(self.line(row)?)
    }

    fn line_holding(&self, anchor: &Anchor) -> Option<LineNo> {
        self.inner.line_holding(anchor).map(|l| self.row_of[l as usize])
    }

    fn lines_at(&self, offsets: &[u64]) -> Vec<Option<LineNo>> {
        self.inner.lines_at(offsets).into_iter().map(|l| l.map(|l| self.row_of[l as usize])).collect()
    }

    fn reordered(&self) -> Option<Reorder<'_>> {
        Some(Reorder { inner: &*self.inner, line_of: &self.line_of, row_of: &self.row_of })
    }

    fn line_in_file(&self, line: LineNo) -> LineNo {
        self.line_of.get(line as usize).map_or(line, |&l| self.inner.line_in_file(l))
    }

    // Records sorted by time are still records (review 2026-11-29, R7).
    fn file_line(&self, line: LineNo) -> Option<LineNo> {
        self.inner.file_line(self.line(line)?)
    }

    fn paired(&self, row: LineNo) -> Option<LineNo> {
        let line = self.inner.paired(self.line(row)?)?;
        self.row_of.get(line as usize).copied()
    }

    fn data_id(&self) -> usize {
        self.data_id
    }
}

/// `source` with its lines sorted by time ([`Merged::sorted`]), or as it is
/// if it doesn't know its lines' times (a text log).
pub fn sort_by_time(source: Box<dyn LogSource>, progress: &Progress) -> Result<Box<dyn LogSource>> {
    if super::concat::start_time(source.as_ref()).is_none() {
        return Ok(source);
    }
    Ok(Box::new(Merged::sorted(source, progress)?))
}

#[cfg(test)]
mod tests;
