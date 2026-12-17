//! Transport: link-layer frames to UDP payloads, TCP segments and
//! Ethernet frames that aren't IP (by their EtherType).
//!
//! Ethernet (with stacked VLAN tags), Linux cooked
//! captures, raw IP and loopback; IPv4 and IPv6 (extension headers); UDP
//! and TCP (segments as they come: [`super::stream`] puts them in order).
//! IP fragments are reassembled in any order, interleaved datagrams
//! included, with bounded memory: incomplete datagrams are dropped after
//! [`FRAGMENT_TIMEOUT_SECS`] of capture time, or when more than
//! [`MAX_PENDING`] are waiting, and counted.

use super::route::Datagram;
use crate::LineNo;
use crate::input::{Skip, SkipKind, Skips};
use std::collections::HashMap;

/// Seconds of capture time an incomplete datagram may wait for fragments.
pub const FRAGMENT_TIMEOUT_SECS: u32 = 30;
/// Incomplete datagrams kept at most.
pub const MAX_PENDING: usize = 4096;

/// A UDP payload: still in the frame, or reassembled from fragments.
pub enum Payload<'a> {
    InFrame(&'a [u8]),
    Assembled(Vec<u8>),
}

/// What a frame carries that is read on: a UDP datagram, a TCP segment,
/// or an Ethernet frame that isn't IP (its MAC addresses, VLAN tags and
/// EtherType in the [`Datagram`]; its bytes after the EtherType and tags;
/// an 802.3 frame's from its LLC header on, to its length).
pub enum Packet<'a> {
    Udp(Datagram, Payload<'a>),
    Tcp(Segment<'a>),
    Eth(Datagram, &'a [u8]),
}

/// A TCP segment, as it is in the frame.
pub struct Segment<'a> {
    /// Its addresses, ports (this direction's) and VLAN tags.
    pub meta: Datagram,
    pub seq: u32,
    /// The TCP flags (FIN 0x01, SYN 0x02, RST 0x04, ACK 0x10).
    pub flags: u8,
    pub payload: &'a [u8],
}

pub const FIN: u8 = 0x01;
pub const SYN: u8 = 0x02;
pub const RST: u8 = 0x04;
pub const ACK: u8 = 0x10;

impl Payload<'_> {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Payload::InFrame(b) => b,
            Payload::Assembled(v) => v,
        }
    }
}

/// What the transport saw, for reporting.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NetStats {
    pub frames: u64,
    pub udp: u64,
    /// Datagrams reassembled from fragments.
    pub reassembled: u64,
    /// Datagrams whose fragments never all arrived.
    pub incomplete: u64,
    /// Frames that weren't IP / UDP, or were too short.
    pub other: u64,
    /// Ethernet frames that aren't IP, passed on by EtherType.
    pub eth: u64,
    /// TCP segments with a payload.
    pub tcp: u64,
    /// Their payload bytes.
    pub tcp_bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FragKey {
    src: [u8; 16],
    dst: [u8; 16],
    id: u32,
    v6: bool,
}

struct Partial {
    /// (offset, bytes) of the IP payload pieces received.
    parts: Vec<(usize, Vec<u8>)>,
    /// Payload length, known once the last fragment arrived.
    total: Option<usize>,
    /// Capture time of the last fragment.
    last: u32,
    /// Addresses and VLAN tags (ports come with the reassembled datagram).
    meta: Datagram,
    /// Where its first fragment came: frame, line, time.
    first: (Option<u64>, LineNo, u32),
}

/// The transport state (pending fragments) of one capture.
#[derive(Default)]
pub struct Net {
    pending: HashMap<FragKey, Partial>,
    pub stats: NetStats,
    now: u32,
    /// The frame being read (its number in the file) and the line the
    /// next message gets: where a datagram that loses a fragment was.
    pub(crate) at: (Option<u64>, LineNo),
    /// Datagrams that lost a fragment, one by one.
    pub(crate) skips: Skips,
}

impl Net {
    /// A transport whose lost datagrams go to `skips`.
    pub(crate) fn with_skips(skips: Skips) -> Net {
        Net { skips, ..Net::default() }
    }

    /// One frame of link type `link` captured at `secs`: calls `out` with
    /// every UDP datagram it completes (its addresses, ports and VLAN tags
    /// and its payload) and its TCP segment.
    pub fn frame<'a>(&mut self, link: u32, data: &'a [u8], secs: u32, out: &mut dyn FnMut(Packet<'a>)) {
        self.begin(secs);
        let ok = match link {
            1 if data.len() >= 14 => {
                let macs = (mac(&data[6..12]), mac(&data[..6]));
                self.ether_payload(be16(data, 12), &data[14..], macs, out)
            }
            // Linux cooked captures: the sender's address only.
            113 if data.len() >= 16 => {
                let src = if be16(data, 4) == 6 { mac(&data[6..12]) } else { [0; 6] };
                self.ether_payload(be16(data, 14), &data[16..], (src, [0; 6]), out)
            }
            276 if data.len() >= 20 => {
                let src = if data[11] == 6 { mac(&data[12..18]) } else { [0; 6] };
                self.ether_payload(be16(data, 0), &data[20..], (src, [0; 6]), out)
            }
            101 | 12 | 14 => self.raw_ip(data, out),
            228 => self.ipv4(data, NO_VLAN, out),
            229 => self.ipv6(data, NO_VLAN, out),
            0 | 108 if data.len() >= 4 => {
                // BSD loopback: the address family, in the capturing host's
                // byte order.
                let fam = u32::from_le_bytes(data[..4].try_into().unwrap());
                let fam = if fam > 0xFFFF { fam.swap_bytes() } else { fam };
                match fam {
                    2 => self.ipv4(&data[4..], NO_VLAN, out),
                    24 | 28 | 30 => self.ipv6(&data[4..], NO_VLAN, out),
                    _ => false,
                }
            }
            _ => false,
        };
        if !ok {
            self.stats.other += 1;
        }
    }

    /// An Ethernet frame given as its EtherType and the bytes after it (a
    /// bus logger's `ETH_Frame` record), captured at `secs`.
    pub fn ether_frame<'a>(&mut self, ethertype: u16, data: &'a [u8], secs: u32, out: &mut dyn FnMut(Packet<'a>)) {
        self.begin(secs);
        if !self.ether_payload(ethertype, data, ([0; 6], [0; 6]), out) {
            self.stats.other += 1;
        }
    }

    fn begin(&mut self, secs: u32) {
        self.stats.frames += 1;
        if secs > self.now {
            self.now = secs;
            self.expire();
        }
    }

    /// Drop the datagrams still incomplete (end of capture).
    pub fn finish(&mut self) {
        let mut left: Vec<Partial> = self.pending.drain().map(|(_, p)| p).collect();
        left.sort_by_key(|p| p.first.1);
        left.into_iter().for_each(|p| self.lost(p));
    }

    fn expire(&mut self) {
        let now = self.now;
        let stale: Vec<FragKey> = (self.pending.iter())
            .filter(|(_, p)| now.saturating_sub(p.last) > FRAGMENT_TIMEOUT_SECS)
            .map(|(k, _)| *k)
            .collect();
        for k in stale {
            let p = self.pending.remove(&k).expect("listed");
            self.lost(p);
        }
    }

    /// A datagram whose fragments didn't all arrive: counted, and listed
    /// with the bytes that did.
    fn lost(&mut self, p: Partial) {
        self.stats.incomplete += 1;
        let (frame, line, secs) = p.first;
        let head = p.parts.iter().find(|(o, _)| *o == 0).map_or_else(Vec::new, |(_, b)| Skip::head_of(b));
        let got: usize = p.parts.iter().map(|(_, b)| b.len()).sum();
        let total = p.total.map_or_else(|| "?".into(), |t| t.to_string());
        self.skips.push(Skip {
            kind: SkipKind::LostFragment,
            line: Some(line),
            time: Some(f64::from(secs)),
            frame,
            offset: None,
            bytes: got as u64,
            detail: format!("{}, {} of {total} bytes in {} fragments", p.meta.describe(), got, p.parts.len()),
            file: String::new(),
            head,
            cut: None,
        });
    }

    /// The payload of an Ethernet frame of type `ty` from and to `macs`
    /// (source, destination; zero: not known).
    fn ether_payload<'a>(
        &mut self,
        mut ty: u16,
        mut d: &'a [u8],
        macs: ([u8; 6], [u8; 6]),
        out: &mut dyn FnMut(Packet<'a>),
    ) -> bool {
        let mut vlan = NO_VLAN;
        let mut tags = 0;
        while matches!(ty, 0x8100 | 0x88A8 | 0x9100 | 0x9101 | 0x9200) && d.len() >= 4 {
            if tags < vlan.len() {
                vlan[tags] = be16(d, 0) & 0x0FFF;
                tags += 1;
            }
            ty = be16(d, 2);
            d = &d[4..];
        }
        let mut sap = 0;
        if ty < 0x0600 {
            // An 802.3 frame: its length (the rest is padding), then LLC:
            // DSAP, SSAP, control.
            d = &d[..d.len().min(usize::from(ty))];
            if d.len() < 3 {
                return false;
            }
            match d {
                // SNAP with OUI 0 carries an EtherType (RFC 1042): read
                // as that type.
                [0xAA, 0xAA, 0x03, 0, 0, 0, a, b, ..] if u16::from_be_bytes([*a, *b]) >= 0x0600 => {
                    ty = u16::from_be_bytes([*a, *b]);
                    d = &d[8..];
                }
                // The length stays its EtherType (`net.ethertype`).
                _ => sap = d[0],
            }
        }
        match ty {
            0x0800 => self.ipv4(d, vlan, out),
            0x86DD => self.ipv6(d, vlan, out),
            _ => {
                let mut meta = Datagram { vlan, ethertype: ty, sap, ..Datagram::default() };
                meta.src[..6].copy_from_slice(&macs.0);
                meta.dst[..6].copy_from_slice(&macs.1);
                self.stats.eth += 1;
                out(Packet::Eth(meta, d));
                true
            }
        }
    }

    fn raw_ip<'a>(&mut self, d: &'a [u8], out: &mut dyn FnMut(Packet<'a>)) -> bool {
        match d.first().map(|b| b >> 4) {
            Some(4) => self.ipv4(d, NO_VLAN, out),
            Some(6) => self.ipv6(d, NO_VLAN, out),
            _ => false,
        }
    }

    fn ipv4<'a>(&mut self, d: &'a [u8], vlan: [u16; 2], out: &mut dyn FnMut(Packet<'a>)) -> bool {
        if d.len() < 20 || d[0] >> 4 != 4 {
            return false;
        }
        let ihl = (d[0] & 0x0F) as usize * 4;
        let total = (be16(d, 2) as usize).min(d.len());
        if ihl < 20 || total < ihl {
            return false;
        }
        let frag = be16(d, 6);
        let (more, offset) = (frag & 0x2000 != 0, (frag & 0x1FFF) as usize * 8);
        let body = &d[ihl..total];
        let mut meta = Datagram { vlan, ..Datagram::default() };
        meta.src[..4].copy_from_slice(&d[12..16]);
        meta.dst[..4].copy_from_slice(&d[16..20]);
        if d[9] != 17 {
            // A fragmented TCP segment isn't read (rare: TCP sizes its own).
            if d[9] == TCP && offset == 0 && !more {
                return self.tcp(body, meta, out);
            }
            return true; // IP, neither UDP nor TCP
        }
        if !more && offset == 0 {
            return self.udp(body, meta, out);
        }
        let key = FragKey { src: meta.src, dst: meta.dst, id: be16(d, 4) as u32, v6: false };
        self.fragment(key, offset, more, body, meta, out)
    }

    fn ipv6<'a>(&mut self, d: &'a [u8], vlan: [u16; 2], out: &mut dyn FnMut(Packet<'a>)) -> bool {
        if d.len() < 40 || d[0] >> 4 != 6 {
            return false;
        }
        let end = (40 + be16(d, 4) as usize).min(d.len());
        let (mut next, mut at) = (d[6], 40);
        let mut frag = None;
        loop {
            match next {
                0 | 43 | 60 if at + 8 <= end => {
                    next = d[at];
                    at += (d[at + 1] as usize + 1) * 8;
                }
                44 if at + 8 <= end => {
                    let fo = be16(d, at + 2);
                    let id = u32::from_be_bytes(d[at + 4..at + 8].try_into().unwrap());
                    frag = Some(((fo >> 3) as usize * 8, fo & 1 != 0, id));
                    next = d[at];
                    at += 8;
                }
                _ => break,
            }
        }
        if at > end {
            return next != 17;
        }
        let body = &d[at..end];
        let mut meta = Datagram { v6: true, vlan, ..Datagram::default() };
        meta.src.copy_from_slice(&d[8..24]);
        meta.dst.copy_from_slice(&d[24..40]);
        if next != 17 {
            if next == TCP && matches!(frag, None | Some((0, false, _))) {
                return self.tcp(body, meta, out);
            }
            return true;
        }
        match frag {
            None | Some((0, false, _)) => self.udp(body, meta, out),
            Some((offset, more, id)) => {
                let key = FragKey { src: meta.src, dst: meta.dst, id, v6: true };
                self.fragment(key, offset, more, body, meta, out)
            }
        }
    }

    /// A TCP segment: passed on (with its payload counted).
    fn tcp<'a>(&mut self, d: &'a [u8], mut meta: Datagram, out: &mut dyn FnMut(Packet<'a>)) -> bool {
        if d.len() < 20 {
            return false;
        }
        let header = usize::from(d[12] >> 4) * 4;
        if header < 20 || header > d.len() {
            return false;
        }
        meta.src_port = be16(d, 0);
        meta.dst_port = be16(d, 2);
        meta.tcp = true;
        let payload = &d[header..];
        if !payload.is_empty() {
            self.stats.tcp += 1;
            self.stats.tcp_bytes += payload.len() as u64;
        }
        let seq = u32::from_be_bytes(d[4..8].try_into().unwrap());
        out(Packet::Tcp(Segment { meta, seq, flags: d[13], payload }));
        true
    }

    fn udp<'a>(&mut self, d: &'a [u8], mut meta: Datagram, out: &mut dyn FnMut(Packet<'a>)) -> bool {
        if d.len() < 8 {
            return false;
        }
        let len = (be16(d, 4) as usize).clamp(8, d.len());
        self.stats.udp += 1;
        meta.src_port = be16(d, 0);
        meta.dst_port = be16(d, 2);
        out(Packet::Udp(meta, Payload::InFrame(&d[8..len])));
        true
    }

    /// Store a fragment of a UDP datagram; when it completes the datagram,
    /// pass the datagram on.
    fn fragment<'a>(
        &mut self,
        key: FragKey,
        offset: usize,
        more: bool,
        body: &[u8],
        meta: Datagram,
        out: &mut dyn FnMut(Packet<'a>),
    ) -> bool {
        if self.pending.len() >= MAX_PENDING && !self.pending.contains_key(&key) {
            // Make room: drop the stalest datagram.
            if let Some(k) = self.pending.iter().min_by_key(|(_, p)| p.last).map(|(k, _)| *k) {
                let p = self.pending.remove(&k).expect("found");
                self.lost(p);
            }
        }
        let (now, first) = (self.now, (self.at.0, self.at.1, self.now));
        let p = self.pending.entry(key).or_insert_with(|| Partial {
            parts: Vec::new(),
            total: None,
            last: now,
            meta,
            first,
        });
        p.last = now;
        if !more {
            p.total = Some(offset + body.len());
        }
        if !p.parts.iter().any(|(o, _)| *o == offset) {
            p.parts.push((offset, body.to_vec()));
        }
        let Some(total) = p.total else { return true };
        p.parts.sort_by_key(|(o, _)| *o);
        let mut covered = 0;
        for (o, b) in &p.parts {
            if *o > covered {
                return true; // a hole: wait for more
            }
            covered = covered.max(o + b.len());
        }
        if covered < total {
            return true;
        }
        let p = self.pending.remove(&key).expect("present");
        let mut whole = vec![0u8; total];
        for (o, b) in &p.parts {
            let n = b.len().min(total.saturating_sub(*o));
            whole[*o..*o + n].copy_from_slice(&b[..n]);
        }
        self.stats.reassembled += 1;
        if whole.len() < 8 {
            return false;
        }
        let len = (be16(&whole, 4) as usize).clamp(8, whole.len());
        let mut meta = p.meta;
        meta.src_port = be16(&whole, 0);
        meta.dst_port = be16(&whole, 2);
        whole.truncate(len);
        whole.drain(..8);
        self.stats.udp += 1;
        out(Packet::Udp(meta, Payload::Assembled(whole)));
        true
    }
}

/// IP protocol number of TCP.
const TCP: u8 = 6;

/// No VLAN tags.
const NO_VLAN: [u16; 2] = [0, 0];

fn mac(b: &[u8]) -> [u8; 6] {
    b[..6].try_into().expect("6 bytes")
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}
