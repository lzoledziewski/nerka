//! TCP: segments into the byte streams they carry, and streams into
//! messages (docs/dev/tcp-and-diagnostics.md).
//!
//! A **half-stream** is one direction of a connection. Its segments are put
//! in order by sequence number: retransmitted bytes are dropped, overlaps
//! trimmed, early segments held (copied) until the bytes before them
//! arrive. Memory is bounded, as for IP fragments: bytes held per
//! half-stream and in all, half-streams kept, and a capture-time timeout;
//! past a bound, or when the connection or the capture ends, the bytes that
//! never came are a **gap** (`Piece::Gap`), and reading resumes at the
//! next message start.
//!
//! `feed` finds the messages in what arrives, by the protocol's
//! [`Protocol::frame_len`]: messages whole in one segment are handed on in
//! place (zero copy, like a UDP datagram's); one spread over segments is
//! gathered into its half-stream's `pend` and handed on as a copy, with the
//! time of the segment that completes it. After a gap, or when a capture
//! starts in the middle of a connection, `sync` finds the next message.
//!
//! Connections are numbered in the order they appear (`net.stream`, as
//! Wireshark's `tcp.stream`); a SYN on ports already used, after that
//! connection carried data or closed, starts a new one. The server's port
//! is the one the SYN went to; without a SYN in the capture, the lower one.

use super::net::{ACK, FIN, RST, SYN};
use super::route::Datagram;
use crate::input::proto::{FrameLen, ProtoId, Protocol};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

/// Seconds of capture time held bytes may wait for the bytes before them.
pub const STREAM_TIMEOUT_SECS: u32 = 30;
/// Bytes held (out of order) per half-stream, at most.
pub const MAX_HELD_PER_HALF: usize = 4 << 20;
/// Bytes held in all, at most.
pub const MAX_HELD: usize = 64 << 20;
/// Segments held per half-stream, at most: one-byte segments each after
/// a hole stay within the bytes but would cost a lookup each.
pub const MAX_HELD_SEGMENTS: usize = 1 << 16;
/// Half-streams kept at once; the least recently active goes first.
pub const MAX_HALVES: usize = 4096;
/// A message longer than this isn't one: a stream out of step.
pub const MAX_MESSAGE: usize = 16 << 20;
/// Connections remembered (for their numbers and server ports); past it,
/// closed ones are forgotten first.
const MAX_CONNS: usize = 1 << 20;

/// What a half-stream yields, in order.
pub(crate) enum Piece<'a> {
    /// The next bytes of the stream.
    Data(Cow<'a, [u8]>),
    /// This many bytes never came.
    Gap(u64),
    /// The stream ends (the connection closed, or the capture): why, for a
    /// message cut there.
    End(&'static str),
}

/// What [`feed`] hands on to be indexed.
pub(crate) enum Out<'b> {
    /// A whole message, for [`Protocol::split`] to check and place.
    Message(&'b [u8]),
    /// Messages [`Protocol::split`] found back to back, at these offsets.
    Found(&'b [u8], &'b [usize]),
    /// Bytes that aren't messages, and why.
    NotMessages(&'b [u8], &'static str),
    /// Bytes that never came.
    Gap(u64),
}

/// One direction of a connection, and where reading it stands.
pub(crate) struct Half {
    /// Its addresses, ports and VLAN tags, with its connection's number.
    pub sender: Datagram,
    pub proto: ProtoId,
    pub reader: Arc<dyn Protocol>,
    /// The next byte's sequence number (none: no byte yet).
    next: Option<u32>,
    /// Where `next` is in the stream, counted from its first byte: what
    /// held segments are keyed by (a sequence number wraps).
    pos: u64,
    /// Segments that came early, by where they start in the stream.
    held: BTreeMap<u64, Vec<u8>>,
    held_bytes: usize,
    /// Capture time of its last segment.
    last: u32,
    /// The start of a message whose rest hasn't come yet.
    pend: Vec<u8>,
    /// Where `split` found messages: reused.
    found: Vec<usize>,
    /// The next byte starts a message (false after a gap, and in a stream
    /// the capture joined in the middle).
    synced: bool,
    /// FIN or RST seen: what comes after is a retransmission.
    closed: bool,
    /// When it was made, for a stable order at the end.
    born: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ConnKey {
    a: ([u8; 16], u16),
    b: ([u8; 16], u16),
    v6: bool,
    vlan: [u16; 2],
}

struct Conn {
    id: u32,
    server: u16,
    data: bool,
    closed: bool,
}

/// The TCP state of one capture.
#[derive(Default)]
pub(crate) struct Streams {
    halves: HashMap<Datagram, Half>,
    conns: HashMap<ConnKey, Conn>,
    next_conn: u32,
    held: usize,
    now: u32,
    born: u64,
}

/// `a - b` in sequence space.
fn after(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

/// The half-stream key of a segment: its direction, without a connection
/// number.
fn half_key(meta: &Datagram) -> Datagram {
    Datagram { stream: 0, ..*meta }
}

impl Streams {
    /// The connection `meta` (a segment with `flags`) belongs to: its
    /// number and the server's port.
    pub fn connection(&mut self, meta: &Datagram, flags: u8, data: bool) -> (u32, u16) {
        let (x, y) = ((meta.src, meta.src_port), (meta.dst, meta.dst_port));
        let (a, b) = if x <= y { (x, y) } else { (y, x) };
        let key = ConnKey { a, b, v6: meta.v6, vlan: meta.vlan };
        let (syn, ack) = (flags & SYN != 0, flags & ACK != 0);
        if let Some(c) = self.conns.get_mut(&key)
            && !(syn && !ack && (c.data || c.closed))
        {
            c.data |= data;
            c.closed |= flags & (FIN | RST) != 0;
            return (c.id, c.server);
        }
        if self.conns.len() >= MAX_CONNS {
            self.conns.retain(|_, c| !c.closed);
            if self.conns.len() >= MAX_CONNS {
                self.conns.clear();
            }
        }
        let server = match (syn, ack) {
            (true, false) => meta.dst_port,
            (true, true) => meta.src_port,
            _ => meta.src_port.min(meta.dst_port),
        };
        let id = self.next_conn;
        self.next_conn = self.next_conn.wrapping_add(1);
        self.conns.insert(key, Conn { id, server, data, closed: flags & (FIN | RST) != 0 });
        (id, server)
    }

    /// Capture time moved to `secs`: half-streams whose held bytes waited
    /// too long give up on the bytes before them.
    pub fn advance<'a>(&mut self, secs: u32, out: &mut dyn FnMut(&mut Half, Piece<'a>)) {
        if secs <= self.now {
            return;
        }
        self.now = secs;
        let mut stale: Vec<(u64, Datagram)> = (self.halves.iter())
            .filter(|(_, h)| !h.held.is_empty() && secs.saturating_sub(h.last) > STREAM_TIMEOUT_SECS)
            .map(|(k, h)| (h.born, *k))
            .collect();
        stale.sort_unstable_by_key(|s| s.0);
        for (_, k) in stale {
            let h = self.halves.get_mut(&k).expect("listed");
            gap(h, &mut self.held, out);
        }
    }

    /// One segment of the half-stream `sender` (with its connection's
    /// number); a new half-stream is read as `route` says (none: not
    /// read).
    #[allow(clippy::too_many_arguments)]
    pub fn segment<'a>(
        &mut self,
        sender: Datagram,
        seq: u32,
        flags: u8,
        payload: Cow<'a, [u8]>,
        route: &mut dyn FnMut() -> Option<(ProtoId, Arc<dyn Protocol>)>,
        out: &mut dyn FnMut(&mut Half, Piece<'a>),
    ) {
        let key = half_key(&sender);
        let syn = flags & SYN != 0;
        if !self.halves.contains_key(&key) {
            let Some((proto, reader)) = route() else { return };
            if payload.is_empty() && !syn {
                return;
            }
            if self.halves.len() >= MAX_HALVES {
                self.evict(out);
            }
            self.born += 1;
            let h = Half {
                sender,
                proto,
                reader,
                next: None,
                pos: 0,
                held: BTreeMap::new(),
                held_bytes: 0,
                last: self.now,
                pend: Vec::new(),
                found: Vec::new(),
                synced: false,
                closed: false,
                born: self.born,
            };
            self.halves.insert(key, h);
        }
        let h = self.halves.get_mut(&key).expect("present");
        h.last = self.now;
        if h.sender.stream != sender.stream {
            // A new connection on the same ports: the old one ends here.
            end(h, &mut self.held, "the connection ended inside a message", out);
            h.sender = sender;
            h.next = None;
            h.closed = false;
        }
        let mut seq = seq;
        if syn {
            if h.next.is_some_and(|n| n != seq.wrapping_add(1)) {
                end(h, &mut self.held, "the connection ended inside a message", out);
            }
            seq = seq.wrapping_add(1);
            h.next = Some(seq);
            h.synced = true;
            h.closed = false;
        }
        if h.closed {
            return; // after FIN / RST: a retransmission
        }
        if h.next.is_none() {
            // Joined in the middle: where messages start is to be found.
            h.next = Some(seq);
            h.synced = false;
        }
        let len = payload.len();
        put(h, &mut self.held, seq, payload, out);
        if flags & RST != 0 {
            end(h, &mut self.held, "the connection was reset inside a message", out);
            h.closed = true;
        } else if flags & FIN != 0 && h.next == Some(seq.wrapping_add(len as u32)) {
            end(h, &mut self.held, "the connection closed inside a message", out);
            h.closed = true;
        }
    }

    /// Make room: a closed half-stream goes, else the least recently
    /// active one, after what it holds.
    fn evict<'a>(&mut self, out: &mut dyn FnMut(&mut Half, Piece<'a>)) {
        let k = (self.halves.iter()).min_by_key(|(_, h)| (!h.closed, h.last, h.born)).map(|(k, _)| *k).expect("full");
        let mut h = self.halves.remove(&k).expect("found");
        end(&mut h, &mut self.held, "the capture had too many connections at once", out);
    }

    /// The end of the capture: every half-stream gives up on what it
    /// waits for.
    pub fn finish<'a>(&mut self, out: &mut dyn FnMut(&mut Half, Piece<'a>)) {
        let mut left: Vec<Half> = self.halves.drain().map(|(_, h)| h).collect();
        left.sort_unstable_by_key(|h| h.born);
        for mut h in left {
            end(&mut h, &mut self.held, "the capture ends inside a message", out);
        }
    }
}

/// `payload` at sequence number `seq` of `h`: on in order, or held; then
/// the held segments it brings in order. A loop, not a recursion: a long
/// run of held segments released at once overflowed the stack (review
/// 2026-12-19).
fn put<'a>(
    h: &mut Half,
    held: &mut usize,
    seq: u32,
    payload: Cow<'a, [u8]>,
    out: &mut dyn FnMut(&mut Half, Piece<'a>),
) {
    // The next to place, then what waits (the last first): the Vec only
    // when a segment is tried again, not per segment.
    let mut item = Some((seq, payload));
    let mut todo: Vec<(u32, Cow<'a, [u8]>)> = Vec::new();
    while let Some((seq, payload)) = item.take().or_else(|| todo.pop()) {
        if payload.is_empty() {
            continue;
        }
        let next = h.next.expect("set before");
        let d = after(seq, next);
        if d <= 0 {
            let old = d.unsigned_abs() as usize;
            if old < payload.len() {
                let fresh = match payload {
                    Cow::Borrowed(b) => Cow::Borrowed(&b[old..]),
                    Cow::Owned(mut v) => {
                        v.drain(..old);
                        Cow::Owned(v)
                    }
                };
                h.next = Some(next.wrapping_add(fresh.len() as u32));
                h.pos += fresh.len() as u64;
                out(h, Piece::Data(fresh));
            } // else all of it came before: a retransmission
            item = ready(h, held);
            continue;
        }
        let n = payload.len();
        if h.held_bytes + n > MAX_HELD_PER_HALF || *held + n > MAX_HELD || h.held.len() >= MAX_HELD_SEGMENTS {
            // No room to wait: the bytes before the first held ones (or
            // before it) are lost; then this one again.
            todo.push((seq, payload));
            if !skip_to_first(h, out) {
                out(h, Piece::Gap(d as u64));
                h.next = Some(seq);
                h.pos += d as u64;
            }
            item = ready(h, held);
            continue;
        }
        let at = h.pos + d as u64;
        match h.held.get(&at) {
            Some(b) if b.len() >= n => continue,
            Some(b) => {
                let old = b.len();
                h.held_bytes -= old;
                *held -= old;
            }
            None => {}
        }
        h.held_bytes += n;
        *held += n;
        h.held.insert(at, payload.into_owned());
    }
}

/// The first held segment if it is now in order (or before it: a part
/// already passed), taken out.
fn ready<'a>(h: &mut Half, held: &mut usize) -> Option<(u32, Cow<'a, [u8]>)> {
    let (&at, _) = h.held.first_key_value()?;
    if at > h.pos {
        return None;
    }
    let bytes = h.held.remove(&at).expect("listed");
    h.held_bytes -= bytes.len();
    *held -= bytes.len();
    let seq = h.next.expect("set before").wrapping_sub((h.pos - at) as u32);
    Some((seq, Cow::Owned(bytes)))
}

/// The bytes before the first held segment never came: a gap up to it.
/// False when nothing is held.
fn skip_to_first<'a>(h: &mut Half, out: &mut dyn FnMut(&mut Half, Piece<'a>)) -> bool {
    let Some((&at, _)) = h.held.first_key_value() else { return false };
    if at > h.pos {
        let missing = at - h.pos;
        out(h, Piece::Gap(missing));
        h.next = h.next.map(|n| n.wrapping_add(missing as u32));
        h.pos = at;
    }
    true
}

/// The bytes before the first held segment never came: a gap, then on.
fn gap<'a>(h: &mut Half, held: &mut usize, out: &mut dyn FnMut(&mut Half, Piece<'a>)) {
    if h.next.is_none() || !skip_to_first(h, out) {
        return;
    }
    if let Some((seq, bytes)) = ready(h, held) {
        put(h, held, seq, bytes, out);
    }
}

/// The stream ends: what it holds after a gap, then the end.
fn end<'a>(h: &mut Half, held: &mut usize, why: &'static str, out: &mut dyn FnMut(&mut Half, Piece<'a>)) {
    while !h.held.is_empty() {
        gap(h, held, out);
    }
    out(h, Piece::End(why));
}

/// [`Protocol::frame_len`] within bounds: a length past [`MAX_MESSAGE`],
/// or asking for bytes that are there, isn't a message.
fn frame_len(p: &dyn Protocol, head: &[u8]) -> FrameLen {
    match p.frame_len(head) {
        FrameLen::Len(n) if n == 0 || n > MAX_MESSAGE => FrameLen::NotMessage,
        FrameLen::Need(n) if n <= head.len() || n > MAX_MESSAGE => FrameLen::NotMessage,
        f => f,
    }
}

/// Where the next message starts in `buf`: the first offset where one
/// starts that the protocol reads whole and that another follows (or the
/// buffer's end), or one that runs past the buffer's end.
pub(crate) fn sync(p: &dyn Protocol, buf: &[u8]) -> Option<usize> {
    let mut found = Vec::new();
    // A start whose message runs past the buffer can't be checked: taken
    // only if no checked one follows.
    let mut tentative = None;
    for i in 0..buf.len() {
        match frame_len(p, &buf[i..]) {
            FrameLen::Need(_) => return tentative.or(Some(i)),
            FrameLen::Len(n) if i + n > buf.len() => {
                tentative.get_or_insert(i);
            }
            FrameLen::Len(n) => {
                found.clear();
                if p.split(&buf[i..i + n], &mut found) != 0 || found.len() != 1 {
                    continue;
                }
                if i + n == buf.len() || !matches!(frame_len(p, &buf[i + n..]), FrameLen::NotMessage) {
                    return Some(i);
                }
            }
            FrameLen::NotMessage => {}
        }
    }
    tentative
}

/// What arrived on half-stream `h`, into messages for `emit`, which says
/// how many bytes of a message it was given weren't one after all
/// ([`Protocol::split`]).
pub(crate) fn feed(h: &mut Half, piece: Piece<'_>, emit: &mut dyn FnMut(&Half, Out<'_>) -> usize) {
    match piece {
        Piece::Data(data) => frame(h, &data, emit),
        Piece::Gap(n) => {
            if !h.pend.is_empty() {
                emit(h, Out::NotMessages(&h.pend, "a message cut by bytes the capture lost"));
                h.pend.clear();
            }
            emit(h, Out::Gap(n));
            h.synced = false;
        }
        Piece::End(why) => {
            if !h.pend.is_empty() {
                emit(h, Out::NotMessages(&h.pend, why));
                h.pend.clear();
            }
        }
    }
}

fn frame(h: &mut Half, bytes: &[u8], emit: &mut dyn FnMut(&Half, Out<'_>) -> usize) {
    let reader = h.reader.clone();
    let p: &dyn Protocol = &*reader;
    let mut k = 0;
    // The rest of a message begun before.
    while !h.pend.is_empty() && k < bytes.len() {
        match frame_len(p, &h.pend) {
            f @ (FrameLen::Len(n) | FrameLen::Need(n)) if n > h.pend.len() => {
                let take = (n - h.pend.len()).min(bytes.len() - k);
                h.pend.extend_from_slice(&bytes[k..k + take]);
                k += take;
                if matches!(f, FrameLen::Len(_)) && h.pend.len() == n {
                    if emit(h, Out::Message(&h.pend)) > 0 {
                        h.synced = false;
                    }
                    h.pend.clear();
                }
            }
            _ => {
                emit(h, Out::NotMessages(&h.pend, "no message starts here"));
                h.pend.clear();
                h.synced = false;
            }
        }
    }
    while k < bytes.len() {
        if !h.synced {
            match sync(p, &bytes[k..]) {
                Some(i) => {
                    if i > 0 {
                        emit(h, Out::NotMessages(&bytes[k..k + i], "no message starts here"));
                    }
                    k += i;
                    h.synced = true;
                }
                None => {
                    emit(h, Out::NotMessages(&bytes[k..], "no message starts here"));
                    return;
                }
            }
        }
        // Whole messages in place (read once, by `split`), then what is
        // left: the start of the next one, or not a message.
        let rest = &bytes[k..];
        let mut found = std::mem::take(&mut h.found);
        found.clear();
        let used = rest.len() - p.split(rest, &mut found);
        if !found.is_empty() {
            emit(h, Out::Found(&rest[..used], &found));
        }
        h.found = found;
        k += used;
        if k == bytes.len() {
            return;
        }
        match frame_len(p, &bytes[k..]) {
            FrameLen::Len(n) if n > bytes.len() - k => {}
            FrameLen::Need(_) => {}
            // A whole message `split` didn't take, or none at all.
            _ => {
                h.synced = false;
                continue;
            }
        }
        h.pend.extend_from_slice(&bytes[k..]);
        return;
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
