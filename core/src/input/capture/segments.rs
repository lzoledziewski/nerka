//! Messages a protocol splits over several of its own (SOME/IP-TP): the
//! segments of one message gathered by sender, protocol and the key the
//! protocol gives, until the last one and every byte before it are in.
//! As IP fragments are: a message waits at most
//! [`super::net::FRAGMENT_TIMEOUT_SECS`] of capture time since its last
//! segment, at most [`MAX_PENDING`] wait (the stalest goes first), and a
//! message is at most [`MAX_MESSAGE`] bytes; those that don't complete
//! are counted and listed.

use crate::input::proto::{ProtoId, SegmentOf};
use std::collections::HashMap;

/// Messages waiting for segments, at most.
pub const MAX_PENDING: usize = 1024;
/// A reassembled message's size, at most (SOME/IP's length field allows
/// 4 GiB).
pub const MAX_MESSAGE: usize = 16 << 20;

/// Which message a segment is of: protocol, sender (its origin) and the
/// protocol's key.
type Key = (ProtoId, usize, u128);

/// A message being gathered.
pub struct Partial {
    /// The header of its first segment seen.
    pub head: Vec<u8>,
    /// (offset, data), in arrival order.
    pub parts: Vec<(usize, Vec<u8>)>,
    /// Its size, once its last segment is in.
    pub total: Option<usize>,
    /// Capture time (seconds) of its last segment.
    pub last: u32,
    /// Where its first segment was: frame, line, time.
    pub first: (Option<u64>, u64, u32, i32),
    pub proto: ProtoId,
}

impl Partial {
    /// Bytes held.
    pub fn got(&self) -> usize {
        self.parts.iter().map(|(_, b)| b.len()).sum()
    }
}

/// The messages being gathered.
#[derive(Default)]
pub struct Segments {
    pending: HashMap<Key, Partial>,
    now: u32,
}

/// What a segment made of its message.
pub enum Added {
    /// Waiting for more.
    Waiting,
    /// Complete: the first segment's header and the data, in order.
    Whole(Vec<u8>, Vec<u8>),
}

impl Segments {
    /// Add segment `s` of protocol `proto` from sender `origin`, seen at
    /// `at` (frame, line, seconds, µs). Messages it pushed out (the
    /// stalest, too old, or too large) go to `lost`.
    pub fn add(
        &mut self,
        proto: ProtoId,
        origin: usize,
        s: &SegmentOf<'_>,
        at: (Option<u64>, u64, u32, i32),
        lost: &mut dyn FnMut(Partial),
    ) -> Added {
        if at.2 > self.now {
            self.now = at.2;
            let now = self.now;
            let stale: Vec<Key> = (self.pending.iter())
                .filter(|(_, p)| now.saturating_sub(p.last) > super::net::FRAGMENT_TIMEOUT_SECS)
                .map(|(k, _)| *k)
                .collect();
            for k in stale {
                lost(self.pending.remove(&k).expect("listed"));
            }
        }
        let key = (proto, origin, s.key);
        if self.pending.len() >= MAX_PENDING
            && !self.pending.contains_key(&key)
            && let Some(k) = self.pending.iter().min_by_key(|(_, p)| p.last).map(|(k, _)| *k)
        {
            lost(self.pending.remove(&k).expect("found"));
        }
        let now = self.now;
        let p = self.pending.entry(key).or_insert_with(|| Partial {
            head: s.head.to_vec(),
            parts: Vec::new(),
            total: None,
            last: now,
            first: at,
            proto,
        });
        p.last = now;
        let end = s.offset.saturating_add(s.data.len());
        if end > MAX_MESSAGE {
            lost(self.pending.remove(&key).expect("just added"));
            return Added::Waiting;
        }
        if !s.more {
            p.total = Some(end);
        }
        if !p.parts.iter().any(|(o, _)| *o == s.offset) {
            p.parts.push((s.offset, s.data.to_vec()));
        }
        let Some(total) = p.total else { return Added::Waiting };
        p.parts.sort_by_key(|(o, _)| *o);
        let mut covered = 0;
        for (o, b) in &p.parts {
            if *o > covered {
                return Added::Waiting;
            }
            covered = covered.max(o + b.len());
        }
        if covered < total {
            return Added::Waiting;
        }
        let p = self.pending.remove(&key).expect("present");
        let mut data = vec![0; total];
        for (o, b) in &p.parts {
            let end = (o + b.len()).min(total);
            if *o < end {
                data[*o..end].copy_from_slice(&b[..end - o]);
            }
        }
        Added::Whole(p.head, data)
    }

    /// The messages still incomplete (end of capture), oldest first.
    pub fn finish(&mut self) -> Vec<Partial> {
        let mut left: Vec<Partial> = self.pending.drain().map(|(_, p)| p).collect();
        left.sort_by_key(|p| p.first.1);
        left
    }
}
