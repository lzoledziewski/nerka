//! Messages a protocol splits over several of its own (SOME/IP-TP): the
//! segments of one message gathered by sender, protocol and the key the
//! protocol gives, until the last one and every byte before it are in.
//! As IP fragments are: a message waits at most
//! [`super::net::FRAGMENT_TIMEOUT_SECS`] of capture time since its last
//! segment, at most [`MAX_PENDING`] wait (the stalest goes first), and a
//! message is at most [`MAX_MESSAGE`] bytes in at most [`MAX_PARTS`]
//! segments; those that don't complete are counted and listed. A segment
//! costs a lookup by offset, not a pass over the others (review
//! 2026-12-19 R11: 80,000 segments of one message took 1.9 s).

use crate::input::proto::{ProtoId, SegmentOf};
use std::collections::{BTreeMap, HashMap};

/// Messages waiting for segments, at most.
pub const MAX_PENDING: usize = 1024;
/// A reassembled message's size, at most (SOME/IP's length field allows
/// 4 GiB).
pub const MAX_MESSAGE: usize = 16 << 20;
/// Segments of one message, at most (a 16 MiB message in SOME/IP-TP's
/// largest segments takes about 12,000).
pub const MAX_PARTS: usize = 1 << 15;

/// Which message a segment is of: protocol, sender (its origin) and the
/// protocol's key.
type Key = (ProtoId, usize, u128);

/// A message being gathered.
pub struct Partial {
    /// The header of its first segment seen.
    pub head: Vec<u8>,
    /// Data by offset (the first to arrive at an offset is kept).
    pub parts: BTreeMap<usize, Vec<u8>>,
    /// The bytes from 0 covered without a hole, and the offset the parts
    /// were looked at up to (each part is looked at once).
    reach: usize,
    seen: usize,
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
        self.parts.values().map(Vec::len).sum()
    }

    /// Take in a part at `offset`; then extend the bytes covered from 0.
    fn put(&mut self, offset: usize, data: &[u8]) {
        if self.parts.contains_key(&offset) {
            return;
        }
        self.parts.insert(offset, data.to_vec());
        if offset < self.seen && offset <= self.reach {
            // Before the parts looked at: it may only extend what they cover.
            self.reach = self.reach.max(offset + data.len());
        }
        while let Some((&o, b)) = self.parts.range(self.seen..).next() {
            if o > self.reach {
                break;
            }
            self.reach = self.reach.max(o + b.len());
            self.seen = o + 1;
        }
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
            parts: BTreeMap::new(),
            reach: 0,
            seen: 0,
            total: None,
            last: now,
            first: at,
            proto,
        });
        p.last = now;
        let end = s.offset.saturating_add(s.data.len());
        if end > MAX_MESSAGE || (p.parts.len() >= MAX_PARTS && !p.parts.contains_key(&s.offset)) {
            lost(self.pending.remove(&key).expect("just added"));
            return Added::Waiting;
        }
        if !s.more {
            p.total = Some(end);
        }
        p.put(s.offset, s.data);
        let Some(total) = p.total else { return Added::Waiting };
        if p.reach < total {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(offset: usize, more: bool, data: &[u8]) -> SegmentOf<'_> {
        SegmentOf { key: 7, offset, more, data, head: b"H" }
    }

    /// Review 2026-12-19 R11: tens of thousands of segments of one message,
    /// the last first and the first last, are joined without a pass over
    /// the others per segment; overlaps and repeats are taken once.
    #[test]
    fn many_segments_of_one_message_are_joined_in_linear_time() {
        let n = 30_000usize;
        let msg: Vec<u8> = (0..n * 16).map(|i| (i % 251) as u8).collect();
        let mut s = Segments::default();
        let mut lost = |_: Partial| panic!("nothing lost");
        let at = (None, 0, 0, 0);
        let mut add = |o: usize, more: bool, len: usize| s.add(0, 1, &seg(o, more, &msg[o..o + len]), at, &mut lost);
        assert!(matches!(add((n - 1) * 16, false, 16), Added::Waiting));
        for i in (1..n - 1).rev() {
            assert!(matches!(add(i * 16, true, 16), Added::Waiting));
        }
        // A repeat and an overlap change nothing.
        assert!(matches!(add(32, true, 16), Added::Waiting));
        assert!(matches!(add(40, true, 16), Added::Waiting));
        match add(0, true, 16) {
            Added::Whole(head, data) => assert_eq!((head, data), (b"H".to_vec(), msg)),
            Added::Waiting => panic!("complete"),
        }
    }

    /// A hole keeps a message waiting until it is filled, also when the
    /// part filling it lies before parts already looked at.
    #[test]
    fn a_hole_is_filled_late() {
        let msg: Vec<u8> = (0..64).collect();
        let mut s = Segments::default();
        let mut lost = |_: Partial| panic!("nothing lost");
        let at = (None, 0, 0, 0);
        let mut add = |o: usize, more: bool, len: usize| s.add(0, 1, &seg(o, more, &msg[o..o + len]), at, &mut lost);
        assert!(matches!(add(0, true, 16), Added::Waiting));
        assert!(matches!(add(32, true, 16), Added::Waiting));
        assert!(matches!(add(48, false, 16), Added::Waiting));
        // Overlapping the hole from before: 8..24, then 24..32 completes it.
        assert!(matches!(add(8, true, 16), Added::Waiting));
        match add(24, true, 8) {
            Added::Whole(_, data) => assert_eq!(data, msg),
            Added::Waiting => panic!("complete"),
        }
    }
}
