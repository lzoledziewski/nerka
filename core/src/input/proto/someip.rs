//! SOME/IP (AUTOSAR PRS_SOMEIP) message headers.
//!
//! ```text
//! message id   4 B  service id u16, method / event id u16      (big endian)
//! length       4 B  bytes after this field: 8 + payload
//! request id   4 B  client id u16, session id u16
//!              4 B  protocol version (1), interface version,
//!                   message type, return code
//! payload
//! ```
//!
//! A UDP datagram can hold several messages back to back. Payloads aren't
//! interpreted (that needs the service's description: FIBEX or ARXML,
//! later); they're shown as hex. Service discovery (service `0xFFFF`,
//! method `0x8100`) is decoded: one row per SD message, its entries and
//! their options in the payload text and the `sd` field, the reboot flag
//! as `sd.reboot`. SOME/IP-TP segments (a type with bit 0x20) are
//! gathered into the message they carry ([`crate::input::capture::segments`]),
//! shown once with its own type; read from TCP as well.

use super::{FrameLen, Origin, Protocol, SegmentOf};
use crate::event::{FieldDef, FieldId, FieldKind, FieldValue, Level};
use crate::input::ColumnDef;
use std::io::Write;

const HEADER_LEN: usize = 16;
const PROTOCOL_VERSION: u8 = 1;
/// The message type's bit for a SOME/IP-TP segment.
const TP_FLAG: u8 = 0x20;

static COLUMNS: [ColumnDef; 7] = [
    ColumnDef::new("service", 6),
    ColumnDef::new("method", 6),
    ColumnDef::new("client", 6),
    ColumnDef::new("session", 7),
    ColumnDef::new("type", 17),
    ColumnDef::new("rc", 10),
    ColumnDef::new("payload", 0),
];

const SERVICE: FieldId = 0;
const METHOD: FieldId = 1;
const CLIENT: FieldId = 2;
const SESSION: FieldId = 3;
const IFACE: FieldId = 4;
const TYPE: FieldId = 5;
const RC: FieldId = 6;
const LEN: FieldId = 7;
const PAYLOAD: FieldId = 8;
const SD: FieldId = 9;
const SD_REBOOT: FieldId = 10;

const SCHEMA: &[FieldDef] = &[
    FieldDef::new("service", FieldKind::U64, false),
    // method or event id
    FieldDef::new("method", FieldKind::U64, false),
    FieldDef::new("client", FieldKind::U64, false),
    FieldDef::new("session", FieldKind::U64, false),
    // interface version
    FieldDef::new("iface", FieldKind::U64, false),
    // REQUEST, NOTIFICATION, RESPONSE, ERROR, …
    FieldDef::new("type", FieldKind::Str, false),
    // return code: E_OK, E_NOT_OK, …
    FieldDef::new("rc", FieldKind::Str, false),
    // payload length in bytes
    FieldDef::new("len", FieldKind::U64, false),
    // the payload as hex, i.e. the `payload` column
    FieldDef::new("payload", FieldKind::Str, true),
    // service discovery: its entries and their options, as in `payload`
    FieldDef::new("sd", FieldKind::Str, false),
    // service discovery: the reboot flag (1: the sender restarted and its
    // session ids haven't wrapped since)
    FieldDef::new("sd.reboot", FieldKind::U64, false),
];

/// The SOME/IP protocol.
pub struct SomeIp;

/// The header of the message at `buf[0]`, if it is well formed and fits.
struct Header<'a> {
    bytes: &'a [u8],
}

impl<'a> Header<'a> {
    fn parse(buf: &'a [u8]) -> Option<Header<'a>> {
        if buf.len() < HEADER_LEN || buf[12] != PROTOCOL_VERSION {
            return None;
        }
        let len = u32::from_be_bytes(buf[4..8].try_into().unwrap()) as usize;
        if len < 8 || buf.len() - 8 < len {
            return None;
        }
        Some(Header { bytes: &buf[..8 + len] })
    }

    fn u16_at(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    fn service(&self) -> u16 {
        self.u16_at(0)
    }

    fn method(&self) -> u16 {
        self.u16_at(2)
    }

    fn client(&self) -> u16 {
        self.u16_at(8)
    }

    fn session(&self) -> u16 {
        self.u16_at(10)
    }

    fn iface(&self) -> u8 {
        self.bytes[13]
    }

    fn msg_type(&self) -> u8 {
        self.bytes[14]
    }

    fn rc(&self) -> u8 {
        self.bytes[15]
    }

    fn payload(&self) -> &'a [u8] {
        &self.bytes[HEADER_LEN..]
    }

    fn is_sd(&self) -> bool {
        self.service() == 0xFFFF && self.method() == 0x8100
    }

    fn is_error(&self) -> bool {
        matches!(self.msg_type(), 0x81 | 0xA1) || self.rc() != 0
    }
}

/// A message type's name; an unknown one in hex.
fn type_name(t: u8) -> Option<&'static str> {
    Some(match t {
        0x00 => "REQUEST",
        0x01 => "REQUEST_NO_RETURN",
        0x02 => "NOTIFICATION",
        0x80 => "RESPONSE",
        0x81 => "ERROR",
        0x20 => "TP_REQUEST",
        0x21 => "TP_REQUEST_NO_RETURN",
        0x22 => "TP_NOTIFICATION",
        0xA0 => "TP_RESPONSE",
        0xA1 => "TP_ERROR",
        _ => return None,
    })
}

/// A return code's name; an unknown one in hex.
fn rc_name(rc: u8) -> Option<&'static str> {
    Some(match rc {
        0x00 => "E_OK",
        0x01 => "E_NOT_OK",
        0x02 => "E_UNKNOWN_SERVICE",
        0x03 => "E_UNKNOWN_METHOD",
        0x04 => "E_NOT_READY",
        0x05 => "E_NOT_REACHABLE",
        0x06 => "E_TIMEOUT",
        0x07 => "E_WRONG_PROTOCOL_VERSION",
        0x08 => "E_WRONG_INTERFACE_VERSION",
        0x09 => "E_MALFORMED_MESSAGE",
        0x0A => "E_WRONG_MESSAGE_TYPE",
        _ => return None,
    })
}

fn named(name: Option<&'static str>, value: u8, out: &mut Vec<u8>) {
    match name {
        Some(n) => out.extend_from_slice(n.as_bytes()),
        None => {
            let _ = write!(out, "0x{value:02x}");
        }
    }
}

/// `[len] 01 02 …`: the payload in hex, with its length; service
/// discovery's entries ([`render_sd`]).
fn render_payload(h: &Header<'_>, out: &mut Vec<u8>) {
    if h.is_sd() {
        out.extend_from_slice(b"SD ");
        if render_sd(h.payload(), out) {
            return;
        }
        out.extend_from_slice(b"malformed ");
    }
    let p = h.payload();
    let _ = write!(out, "[{}]", p.len());
    for b in p {
        let _ = write!(out, " {b:02x}");
    }
}

/// An SD entry's type, by its number and whether its TTL is 0.
fn entry_name(t: u8, stop: bool) -> Option<&'static str> {
    Some(match (t, stop) {
        (0x00, _) => "FindService",
        (0x01, false) => "OfferService",
        (0x01, true) => "StopOfferService",
        (0x06, false) => "SubscribeEventgroup",
        (0x06, true) => "StopSubscribeEventgroup",
        (0x07, false) => "SubscribeEventgroupAck",
        (0x07, true) => "SubscribeEventgroupNack",
        _ => return None,
    })
}

/// An SD option as text: `udp 10.0.0.5:30501`, `multicast udp
/// 239.0.0.1:30490`, `config a=b,c`, `priority 1 weight 2`.
fn sd_option(t: u8, d: &[u8]) -> String {
    let proto = |p: u8| match p {
        0x06 => "tcp".to_owned(),
        0x11 => "udp".to_owned(),
        p => format!("proto 0x{p:02x}"),
    };
    let port = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]);
    match (t, d.len()) {
        (0x04 | 0x14 | 0x24, 9..) => {
            let ip = std::net::Ipv4Addr::new(d[1], d[2], d[3], d[4]);
            let kind = match t {
                0x14 => "multicast ",
                0x24 => "sd ",
                _ => "",
            };
            format!("{kind}{} {ip}:{}", proto(d[6]), port(&d[7..9]))
        }
        (0x06 | 0x16 | 0x26, 21..) => {
            let ip = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(&d[1..17]).expect("16 bytes"));
            let kind = match t {
                0x16 => "multicast ",
                0x26 => "sd ",
                _ => "",
            };
            format!("{kind}{} [{ip}]:{}", proto(d[18]), port(&d[19..21]))
        }
        (0x01, 1..) => {
            // Strings, each behind its length, up to a 0.
            let mut items = Vec::new();
            let mut rest = &d[1..];
            while let Some((&n, tail)) = rest.split_first() {
                if n == 0 || tail.len() < n as usize {
                    break;
                }
                items.push(String::from_utf8_lossy(&tail[..n as usize]).into_owned());
                rest = &tail[n as usize..];
            }
            format!("config {}", items.join(","))
        }
        (0x02, 5..) => format!("priority {} weight {}", port(&d[1..3]), port(&d[3..5])),
        (t, _) => format!("option 0x{t:02x}"),
    }
}

/// Service discovery's payload as text: its flags, then each entry with
/// its options, `; ` between them:
/// `reboot unicast: OfferService 0x1234.0x0001 v1.0 ttl 3 udp
/// 10.0.0.5:30501`. False if it isn't well formed (nothing written).
fn render_sd(p: &[u8], out: &mut Vec<u8>) -> bool {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    if p.len() < 12 {
        return false;
    }
    let entries_len = be32(&p[4..8]);
    let Some(entries) = p.get(8..8 + entries_len) else { return false };
    if entries_len % 16 != 0 {
        return false;
    }
    let rest = &p[8 + entries_len..];
    if rest.len() < 4 {
        return false;
    }
    let options_len = be32(rest);
    let Some(mut opts) = rest.get(4..4 + options_len) else { return false };
    let mut options = Vec::new();
    while opts.len() >= 3 {
        // The length counts what follows the type: a reserved byte, then
        // the option's own.
        let len = u16::from_be_bytes([opts[0], opts[1]]) as usize;
        let Some(d) = opts.get(3..3 + len) else { return false };
        if len == 0 {
            return false;
        }
        options.push(sd_option(opts[2], d));
        opts = &opts[3 + len..];
    }
    let mut text = String::new();
    let flags = p[0];
    let named: Vec<&str> =
        [(0x80, "reboot"), (0x40, "unicast")].iter().filter(|(bit, _)| flags & bit != 0).map(|(_, n)| *n).collect();
    text.push_str(&named.join(" "));
    text.push(':');
    for (i, e) in entries.as_chunks::<16>().0.iter().enumerate() {
        use std::fmt::Write as _;
        text.push_str(if i == 0 { " " } else { "; " });
        let ttl = u32::from_be_bytes([0, e[9], e[10], e[11]]);
        let (service, instance) = (u16::from_be_bytes([e[4], e[5]]), u16::from_be_bytes([e[6], e[7]]));
        match entry_name(e[0], ttl == 0) {
            Some(n) => text.push_str(n),
            None => {
                let _ = write!(text, "entry 0x{:02x}", e[0]);
            }
        }
        let _ = write!(text, " 0x{service:04x}.0x{instance:04x}");
        if e[0] >= 0x04 {
            let counter = e[13] & 0x0f;
            let _ = write!(text, " eg 0x{:04x} v{}", u16::from_be_bytes([e[14], e[15]]), e[8]);
            if counter != 0 {
                let _ = write!(text, " counter {counter}");
            }
        } else {
            let _ = write!(text, " v{}.{}", e[8], u32::from_be_bytes([e[12], e[13], e[14], e[15]]));
        }
        match ttl {
            0xff_ffff => text.push_str(" ttl forever"),
            0 => {}
            t => {
                let _ = write!(text, " ttl {t}");
            }
        }
        let runs = [(e[1] as usize, (e[3] >> 4) as usize), (e[2] as usize, (e[3] & 0x0f) as usize)];
        for (first, n) in runs {
            for k in first..first + n {
                match options.get(k) {
                    Some(o) => {
                        text.push(' ');
                        text.push_str(o);
                    }
                    None => {
                        let _ = write!(text, " option {k}?");
                    }
                }
            }
        }
    }
    out.extend_from_slice(text.as_bytes());
    true
}

impl Protocol for SomeIp {
    fn name(&self) -> &str {
        "SOMEIP"
    }

    fn columns(&self) -> &[ColumnDef] {
        &COLUMNS
    }

    fn schema(&self) -> &[FieldDef] {
        SCHEMA
    }

    fn split(&self, datagram: &[u8], found: &mut Vec<usize>) -> usize {
        let mut pos = 0;
        while let Some(h) = Header::parse(&datagram[pos..]) {
            found.push(pos);
            pos += h.bytes.len();
        }
        datagram.len() - pos
    }

    fn streams(&self) -> bool {
        true
    }

    /// The length field, once the protocol version says it is SOME/IP.
    fn frame_len(&self, head: &[u8]) -> FrameLen {
        if head.len() < HEADER_LEN {
            return FrameLen::Need(HEADER_LEN);
        }
        let len = u32::from_be_bytes(head[4..8].try_into().unwrap()) as usize;
        if head[12] != PROTOCOL_VERSION || len < 8 {
            return FrameLen::NotMessage;
        }
        FrameLen::Len(8 + len)
    }

    fn segmented(&self) -> bool {
        true
    }

    /// A SOME/IP-TP segment: a type with bit 0x20, then offset (in
    /// 16-byte units, the high 28 bits) and the more flag (bit 0).
    fn segment<'m>(&self, msg: &'m [u8]) -> Option<SegmentOf<'m>> {
        let h = Header::parse(msg)?;
        let p = h.payload();
        if h.msg_type() & TP_FLAG == 0 || p.len() < 4 {
            return None;
        }
        let tp = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
        // As Wireshark's: messages that differ only in their type or
        // interface version are different messages.
        let key = u128::from(h.service()) << 64
            | u128::from(h.method()) << 48
            | u128::from(h.client()) << 32
            | u128::from(h.session()) << 16
            | u128::from(h.iface()) << 8
            | u128::from(h.msg_type());
        Some(SegmentOf {
            key,
            offset: (tp & !0x0f) as usize,
            more: tp & 1 != 0,
            data: &p[4..],
            head: &h.bytes[..HEADER_LEN],
        })
    }

    /// The header with the length of the whole and its type without the
    /// TP bit, then the data.
    fn join(&self, head: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let len = u32::try_from(8 + data.len()).ok()?;
        let mut out = Vec::with_capacity(HEADER_LEN + data.len());
        out.extend_from_slice(head.get(..HEADER_LEN)?);
        out[4..8].copy_from_slice(&len.to_be_bytes());
        out[14] &= !TP_FLAG;
        out.extend_from_slice(data);
        Some(out)
    }

    fn render(&self, msg: &[u8], _at: &Origin<'_>, out: &mut Vec<u8>) {
        let Some(h) = Header::parse(msg) else { return };
        let _ =
            write!(out, "0x{:04x}\t0x{:04x}\t0x{:04x}\t0x{:04x}\t", h.service(), h.method(), h.client(), h.session());
        named(type_name(h.msg_type()), h.msg_type(), out);
        out.push(b'\t');
        named(rc_name(h.rc()), h.rc(), out);
        out.push(b'\t');
        render_payload(&h, out);
    }

    fn detail(&self, msg: &[u8], at: &Origin<'_>) -> Vec<String> {
        let mut out = Vec::new();
        self.render(msg, at, &mut out);
        String::from_utf8_lossy(&out).split('\t').map(str::to_owned).collect()
    }

    fn field<'m>(&self, msg: &'m [u8], _at: &Origin<'m>, id: FieldId) -> Option<FieldValue<'m>> {
        let h = Header::parse(msg)?;
        let n = |v: u16| Some(FieldValue::U64(v.into()));
        let s = |name: Option<&'static str>, v: u8| {
            let mut out = Vec::new();
            named(name, v, &mut out);
            Some(FieldValue::Str(out.into()))
        };
        match id {
            SERVICE => n(h.service()),
            METHOD => n(h.method()),
            CLIENT => n(h.client()),
            SESSION => n(h.session()),
            IFACE => Some(FieldValue::U64(h.iface().into())),
            TYPE => s(type_name(h.msg_type()), h.msg_type()),
            RC => s(rc_name(h.rc()), h.rc()),
            LEN => Some(FieldValue::U64(h.payload().len() as u64)),
            PAYLOAD => {
                let mut out = Vec::new();
                render_payload(&h, &mut out);
                Some(FieldValue::Str(out.into()))
            }
            SD if h.is_sd() => {
                let mut out = Vec::new();
                render_sd(h.payload(), &mut out).then(|| FieldValue::Str(out.into()))
            }
            SD_REBOOT if h.is_sd() && !h.payload().is_empty() => Some(FieldValue::U64(u64::from(h.payload()[0] >> 7))),
            _ => None,
        }
    }

    /// Errors (an `ERROR` type or a return code other than `E_OK`) are
    /// errors; everything else is info.
    fn level(&self, msg: &[u8], _at: &Origin<'_>) -> Option<Level> {
        let h = Header::parse(msg)?;
        Some(if h.is_error() { Level::Error } else { Level::Info })
    }
}

/// One SOME/IP message (for tests and examples).
pub fn encode(service: u16, method: u16, client: u16, session: u16, msg_type: u8, rc: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&service.to_be_bytes());
    out.extend_from_slice(&method.to_be_bytes());
    out.extend_from_slice(&(8 + payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&client.to_be_bytes());
    out.extend_from_slice(&session.to_be_bytes());
    out.extend_from_slice(&[PROTOCOL_VERSION, 1, msg_type, rc]);
    out.extend_from_slice(payload);
    out
}

/// A service discovery payload (for tests and examples): flags (0x80
/// reboot, 0x40 unicast), entries, options.
pub fn sd(flags: u8, entries: &[[u8; 16]], options: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![flags, 0, 0, 0];
    out.extend_from_slice(&((entries.len() * 16) as u32).to_be_bytes());
    entries.iter().for_each(|e| out.extend_from_slice(e));
    let opts: Vec<u8> = options.concat();
    out.extend_from_slice(&(opts.len() as u32).to_be_bytes());
    out.extend_from_slice(&opts);
    out
}

/// An SD entry (for tests and examples): `t` its type (0x00 / 0x01
/// service, 0x06 / 0x07 eventgroup), `last` the minor version (service)
/// or the eventgroup, `options` the first run of options (index, count).
pub fn sd_entry(t: u8, service: u16, instance: u16, major: u8, ttl: u32, last: u32, options: (u8, u8)) -> [u8; 16] {
    let mut e = [0u8; 16];
    e[0] = t;
    e[1] = options.0;
    e[3] = options.1 << 4;
    e[4..6].copy_from_slice(&service.to_be_bytes());
    e[6..8].copy_from_slice(&instance.to_be_bytes());
    e[8] = major;
    e[9..12].copy_from_slice(&ttl.to_be_bytes()[1..]);
    e[12..16].copy_from_slice(&last.to_be_bytes());
    e
}

/// An IPv4 endpoint option (for tests and examples): `t` 0x04 endpoint,
/// 0x14 multicast, 0x24 SD endpoint; `l4` 0x06 TCP, 0x11 UDP.
pub fn sd_ipv4(t: u8, addr: [u8; 4], l4: u8, port: u16) -> Vec<u8> {
    let mut o = vec![0, 9, t, 0];
    o.extend_from_slice(&addr);
    o.extend_from_slice(&[0, l4]);
    o.extend_from_slice(&port.to_be_bytes());
    o
}

/// A message as SOME/IP-TP segments of `size` bytes of payload each (a
/// multiple of 16; for tests and examples).
pub fn tp_segments(
    service: u16,
    method: u16,
    client: u16,
    session: u16,
    msg_type: u8,
    payload: &[u8],
    size: usize,
) -> Vec<Vec<u8>> {
    let chunks: Vec<&[u8]> = payload.chunks(size).collect();
    let n = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let tp = (i * size) as u32 | u32::from(i + 1 < n);
            let mut p = tp.to_be_bytes().to_vec();
            p.extend_from_slice(c);
            encode(service, method, client, session, msg_type | TP_FLAG, 0, &p)
        })
        .collect()
}
