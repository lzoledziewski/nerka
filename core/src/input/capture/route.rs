//! Which protocol a UDP datagram, a TCP connection or an Ethernet frame
//! (not IP) is: rules over its ports, addresses, VLAN tags, transport and
//! EtherType (docs/user/protocol-definitions.md → "Matching",
//! docs/dev/capture-rules.md).
//!
//! A rule names only what it cares about; the rest matches anything, UDP
//! and TCP alike (a protocol is the same on either). Written as
//! text (CLI, settings): `3490`, `30000-30100`, `udp=3490`, `tcp=13400`,
//! `port=3490,src=10.0.0.0/8,dst=fe80::1,sport=50000,vlan=5,transport=tcp`;
//! `*` matches every datagram. On TCP, `port` is the server's port (where
//! the connection was opened to) and `sport` the client's, in both
//! directions; `src` and `dst` are the direction's own. `eth=0x88F7`
//! matches Ethernet frames of that EtherType (after VLAN tags), with
//! `vlan`, and `src` / `dst` as MAC addresses; `eth=llc` 802.3 frames (a
//! length where the EtherType would be, then LLC), with `sap=0x42` those
//! of one DSAP; IP rules never match them, nor they IP. A datagram goes to the protocol of the most specific rule
//! that matches it (more conditions, then longer address prefixes); of
//! equally specific rules, the user's win over defaults, then the protocol
//! listed first (DLT, SOME/IP, syslog, then loaded ones). A port range
//! counts as one condition, as a single port does; naming the transport
//! is one too. A UDP datagram no rule matches is matched again as if sent
//! the other way ([`Datagram::reversed`]), so a reply from a known port is
//! read.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// What the transport knows about a UDP datagram or a TCP segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Datagram {
    /// IPv4 addresses in the first 4 bytes.
    pub src: [u8; 16],
    pub dst: [u8; 16],
    pub v6: bool,
    pub src_port: u16,
    pub dst_port: u16,
    /// VLAN ids of its tags, outer first; 0: none.
    pub vlan: [u16; 2],
    /// TCP, not UDP.
    pub tcp: bool,
    /// A TCP connection's number in the capture, from 0 in the order they
    /// appear (Wireshark's `tcp.stream`); 0 for UDP.
    pub stream: u32,
    /// An Ethernet frame that isn't IP: its EtherType (0: IP), as in the
    /// frame; below 0x0600, an 802.3 frame's length
    /// ([`Self::is_llc`]). `src` and `dst` then hold the MAC addresses
    /// in their first 6 bytes (all zero: not known, as in an MF4
    /// `ETH_Frame`); ports are 0.
    pub ethertype: u16,
    /// An 802.3 frame's DSAP (its LLC header's first byte).
    pub sap: u8,
}

/// [`Match::ethertype`] for 802.3 frames (`eth=llc`): an 802.3 frame
/// read on has a length of 3 or more (its LLC header), so this is never
/// a frame's own.
pub const LLC: u16 = 1;

/// `0x88f7`, or `llc` for an 802.3 frame.
pub fn ethertype_text(e: u16) -> String {
    if e == LLC { "llc".into() } else { format!("{e:#06x}") }
}

impl Datagram {
    /// `10.0.0.1:3490 → 10.0.0.2:3490 VLAN 5`: ports left out when not
    /// known (a fragment), VLANs when untagged.
    pub fn describe(&self) -> String {
        use crate::input::proto::addr_text;
        if self.ethertype != 0 {
            let mac = |a: &[u8; 16]| mac_text(a).unwrap_or_else(|| "?".into());
            let what = match self.ethertype {
                e if self.is_llc() => format!("802.3 length {e} DSAP {:#04x}", self.sap),
                e => format!("EtherType {e:#06x}"),
            };
            let mut out = format!("{} → {} {what}", mac(&self.src), mac(&self.dst));
            for v in self.vlan.iter().filter(|&&v| v != 0) {
                out.push_str(&format!(" VLAN {v}"));
            }
            return out;
        }
        let (src, dst) = (addr_text(&self.src, self.v6), addr_text(&self.dst, self.v6));
        let mut out = if self.src_port == 0 && self.dst_port == 0 {
            format!("{src} → {dst}")
        } else if self.v6 {
            format!("[{src}]:{} → [{dst}]:{}", self.src_port, self.dst_port)
        } else {
            format!("{src}:{} → {dst}:{}", self.src_port, self.dst_port)
        };
        for v in self.vlan.iter().filter(|&&v| v != 0) {
            out.push_str(&format!(" VLAN {v}"));
        }
        if self.tcp {
            out.push_str(&format!(" TCP stream {}", self.stream));
        }
        out
    }

    /// An 802.3 frame: a length where the EtherType would be, then LLC.
    pub fn is_llc(&self) -> bool {
        (1..0x0600).contains(&self.ethertype)
    }

    /// The datagram as if sent the other way: addresses and ports
    /// swapped (a UDP reply matched by the rule of its request).
    pub fn reversed(&self) -> Datagram {
        Datagram { src: self.dst, dst: self.src, src_port: self.dst_port, dst_port: self.src_port, ..*self }
    }
}

/// A MAC address (the first 6 bytes) as text, `02:00:00:00:00:01`; none
/// when all zero (not known).
pub fn mac_text(a: &[u8; 16]) -> Option<String> {
    let m = &a[..6];
    (m.iter().any(|&b| b != 0)).then(|| m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"))
}

/// `02:00:00:00:00:01` or `02-00-00-00-00-01`: six bytes of two hex digits.
fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let sep = if s.contains('-') { '-' } else { ':' };
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() != 6 || parts.iter().any(|p| p.len() != 2) {
        return None;
    }
    let mut out = [0u8; 6];
    for (o, p) in out.iter_mut().zip(parts) {
        *o = u8::from_str_radix(p, 16).ok()?;
    }
    Some(out)
}

/// The EtherTypes IP and VLAN tags have: matched by port rules, or read
/// through.
const NOT_ETH: [(u16, &str); 7] = [
    (0x0800, "IPv4"),
    (0x86DD, "IPv6"),
    (0x8100, "a VLAN tag"),
    (0x88A8, "a VLAN tag"),
    (0x9100, "a VLAN tag"),
    (0x9101, "a VLAN tag"),
    (0x9200, "a VLAN tag"),
];

/// An address and how many of its leading bits count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    addr: [u8; 16],
    v6: bool,
    bits: u8,
}

impl Prefix {
    fn matches(&self, addr: &[u8; 16], v6: bool) -> bool {
        if self.v6 != v6 {
            return false;
        }
        let full = usize::from(self.bits / 8);
        if self.addr[..full] != addr[..full] {
            return false;
        }
        let rest = self.bits % 8;
        rest == 0 || (self.addr[full] ^ addr[full]) & (0xFF << (8 - rest)) == 0
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let max = if self.v6 { 128 } else { 32 };
        if self.v6 {
            write!(f, "{}", Ipv6Addr::from(self.addr))?;
        } else {
            write!(f, "{}", Ipv4Addr::new(self.addr[0], self.addr[1], self.addr[2], self.addr[3]))?;
        }
        if self.bits != max {
            write!(f, "/{}", self.bits)?;
        }
        Ok(())
    }
}

impl FromStr for Prefix {
    type Err = String;

    fn from_str(s: &str) -> Result<Prefix, String> {
        let (addr, bits) = match s.split_once('/') {
            Some((a, b)) => (a, Some(b.parse::<u8>().map_err(|_| format!("`{b}` isn't a prefix length"))?)),
            None => (s, None),
        };
        let mut out = [0u8; 16];
        let v6 = if let Ok(a) = Ipv4Addr::from_str(addr) {
            out[..4].copy_from_slice(&a.octets());
            false
        } else if let Ok(a) = Ipv6Addr::from_str(addr) {
            out = a.octets();
            true
        } else {
            return Err(format!("`{addr}` isn't an IP address"));
        };
        let max = if v6 { 128 } else { 32 };
        let bits = bits.unwrap_or(max);
        if bits > max {
            return Err(format!("/{bits} is longer than the address ({max} bits)"));
        }
        Ok(Prefix { addr: out, v6, bits })
    }
}

/// A rule: every condition it gives must hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Match {
    /// UDP destination ports (inclusive range).
    pub port: Option<(u16, u16)>,
    /// UDP source ports.
    pub sport: Option<(u16, u16)>,
    pub src: Option<Prefix>,
    pub dst: Option<Prefix>,
    /// One of the datagram's VLAN tags.
    pub vlan: Option<u16>,
    /// Only UDP (`false`) or only TCP (`true`).
    pub tcp: Option<bool>,
    /// An Ethernet frame of this EtherType (not IP; [`LLC`]: 802.3): the
    /// rule matches only such frames, and IP rules never do.
    pub ethertype: Option<u16>,
    /// An 802.3 frame's DSAP.
    pub sap: Option<u8>,
    /// An Ethernet frame's MAC addresses.
    pub src_mac: Option<[u8; 6]>,
    pub dst_mac: Option<[u8; 6]>,
}

impl Match {
    /// A rule on the destination port only.
    pub fn port(port: u16) -> Match {
        Match { port: Some((port, port)), ..Match::default() }
    }

    pub fn matches(&self, d: &Datagram) -> bool {
        let in_range = |r: Option<(u16, u16)>, p: u16| r.is_none_or(|(a, b)| (a..=b).contains(&p));
        if let Some(e) = self.ethertype {
            let mac = |want: Option<[u8; 6]>, a: &[u8; 16]| want.is_none_or(|m| a[..6] == m);
            let ty = if e == LLC { d.is_llc() } else { d.ethertype == e };
            return ty
                && self.sap.is_none_or(|s| d.sap == s)
                && mac(self.src_mac, &d.src)
                && mac(self.dst_mac, &d.dst)
                && self.vlan.is_none_or(|v| d.vlan.contains(&v) && v != 0);
        }
        d.ethertype == 0
            && in_range(self.port, d.dst_port)
            && in_range(self.sport, d.src_port)
            && self.src.is_none_or(|p| p.matches(&d.src, d.v6))
            && self.dst.is_none_or(|p| p.matches(&d.dst, d.v6))
            && self.vlan.is_none_or(|v| d.vlan.contains(&v) && v != 0)
            && self.tcp.is_none_or(|t| t == d.tcp)
    }

    /// How much a rule says: conditions, then address prefix bits. Larger
    /// wins.
    pub fn specificity(&self) -> (usize, u32) {
        let conditions = usize::from(self.port.is_some())
            + usize::from(self.sport.is_some())
            + usize::from(self.src.is_some())
            + usize::from(self.dst.is_some())
            + usize::from(self.vlan.is_some())
            + usize::from(self.tcp.is_some())
            + usize::from(self.ethertype.is_some())
            + usize::from(self.sap.is_some())
            + usize::from(self.src_mac.is_some())
            + usize::from(self.dst_mac.is_some());
        let bits = self.src.map_or(0, |p| u32::from(p.bits)) + self.dst.map_or(0, |p| u32::from(p.bits));
        (conditions, bits)
    }

    /// The rule as it is written, given one condition at a time
    /// (`key=value`; `port` alone may be a bare number or range). A whole
    /// rule is then [checked](Self::check).
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        let transport = |m: &mut Match, tcp: bool| {
            m.tcp = Some(tcp);
            m.port = Some(range(value)?);
            Ok::<(), String>(())
        };
        match key.trim() {
            "port" => self.port = Some(range(value)?),
            "udp" => transport(self, false)?,
            "tcp" => transport(self, true)?,
            "eth" => self.ethertype = Some(ethertype(value)?),
            "sap" => self.sap = Some(sap(value)?),
            "sport" => self.sport = Some(range(value)?),
            "src" => match parse_mac(value) {
                Some(m) => self.src_mac = Some(m),
                None => self.src = Some(value.parse()?),
            },
            "dst" => match parse_mac(value) {
                Some(m) => self.dst_mac = Some(m),
                None => self.dst = Some(value.parse()?),
            },
            "vlan" => {
                let v: u16 = value.parse().map_err(|_| format!("`{value}` isn't a VLAN id"))?;
                if !(1..=4094).contains(&v) {
                    return Err(format!("VLAN id {v} isn't 1 to 4094"));
                }
                self.vlan = Some(v);
            }
            "transport" => {
                self.tcp = Some(match value.to_ascii_lowercase().as_str() {
                    "udp" => false,
                    "tcp" => true,
                    _ => return Err(format!("`{value}` isn't a transport (udp, tcp)")),
                })
            }
            other => {
                return Err(format!(
                    "`{other}` isn't a rule key (port, udp, tcp, eth, sap, sport, src, dst, vlan, transport)"
                ));
            }
        }
        Ok(())
    }

    /// Whether the conditions go together: an Ethernet rule has no ports,
    /// transport or IP addresses; MAC addresses need `eth=`, a SAP
    /// `eth=llc`.
    pub fn check(&self) -> Result<(), String> {
        if self.sap.is_some() && self.ethertype != Some(LLC) {
            return Err("a SAP is matched on 802.3 frames only: give eth=llc".into());
        }
        if self.ethertype.is_some() {
            let ip = [
                (self.port.is_some(), "a port"),
                (self.sport.is_some(), "a source port"),
                (self.tcp.is_some(), "a transport"),
                (self.src.is_some() || self.dst.is_some(), "an IP address"),
            ];
            if let Some((_, what)) = ip.iter().find(|(given, _)| *given) {
                return Err(format!("an Ethernet rule (eth=) can't have {what}: it isn't IP"));
            }
        } else if self.src_mac.is_some() || self.dst_mac.is_some() {
            return Err("a MAC address is matched on Ethernet frames only: give eth=ETHERTYPE".into());
        }
        Ok(())
    }
}

/// `0x88F7` or `35063`: an EtherType of a frame that isn't IP; `llc`:
/// an 802.3 frame.
fn ethertype(s: &str) -> Result<u16, String> {
    if s.eq_ignore_ascii_case("llc") {
        return Ok(LLC);
    }
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u16::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    };
    let Some(n) = n else { return Err(format!("`{s}` isn't an EtherType (0x88F7)")) };
    if n < 0x0600 {
        return Err(format!("`{s}` isn't an EtherType (0x0600 and up; below is an 802.3 frame's length: eth=llc)"));
    }
    if let Some((_, what)) = NOT_ETH.iter().find(|(e, _)| *e == n) {
        return Err(format!("{n:#06x} is {what}, read by the transport: match IP by its ports (udp=, tcp=)"));
    }
    Ok(n)
}

/// `0x42` or `66`: an LLC service access point.
fn sap(s: &str) -> Result<u8, String> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u8::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
    .ok_or_else(|| format!("`{s}` isn't a SAP (0x00 to 0xff)"))
}

fn range(s: &str) -> Result<(u16, u16), String> {
    let port = |p: &str| p.trim().parse::<u16>().map_err(|_| format!("`{}` isn't a port", p.trim()));
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (port(a)?, port(b)?),
        None => {
            let p = port(s)?;
            (p, p)
        }
    };
    if a > b {
        return Err(format!("{a}-{b}: the first port is larger"));
    }
    Ok((a, b))
}

impl FromStr for Match {
    type Err = String;

    fn from_str(s: &str) -> Result<Match, String> {
        let s = s.trim();
        let mut m = Match::default();
        if s == "*" {
            return Ok(m);
        }
        if s.is_empty() {
            return Err("an empty rule (write `*` for every datagram)".into());
        }
        for part in s.split(',') {
            match part.split_once('=') {
                Some((k, v)) => m.set(k, v)?,
                None => m.set("port", part)?,
            }
        }
        m.check()?;
        Ok(m)
    }
}

impl fmt::Display for Match {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        let range = |(a, b): (u16, u16)| if a == b { a.to_string() } else { format!("{a}-{b}") };
        let only_port = self.sport.is_none()
            && self.src.is_none()
            && self.dst.is_none()
            && self.vlan.is_none()
            && self.tcp.is_none();
        let mac = |m: [u8; 6]| m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");
        if let Some(e) = self.ethertype {
            parts.push(format!("eth={}", ethertype_text(e)));
        }
        if let Some(s) = self.sap {
            parts.push(format!("sap={s:#04x}"));
        }
        // The transport with the port in one key: `udp=3490`.
        let named = self.tcp.filter(|_| self.port.is_some());
        if let Some(p) = self.port {
            parts.push(match named {
                Some(true) => format!("tcp={}", range(p)),
                Some(false) => format!("udp={}", range(p)),
                None if only_port => range(p),
                None => format!("port={}", range(p)),
            });
        }
        if let Some(p) = self.sport {
            parts.push(format!("sport={}", range(p)));
        }
        if let Some(p) = self.src {
            parts.push(format!("src={p}"));
        }
        if let Some(p) = self.dst {
            parts.push(format!("dst={p}"));
        }
        if let Some(m) = self.src_mac {
            parts.push(format!("src={}", mac(m)));
        }
        if let Some(m) = self.dst_mac {
            parts.push(format!("dst={}", mac(m)));
        }
        if let Some(v) = self.vlan {
            parts.push(format!("vlan={v}"));
        }
        if let (Some(t), None) = (self.tcp, named) {
            parts.push(format!("transport={}", if t { "tcp" } else { "udp" }));
        }
        if parts.is_empty() { f.write_str("*") } else { f.write_str(&parts.join(",")) }
    }
}

/// A rule for a protocol by its name (`DLT`, `SOMEIP`, `syslog`, a
/// definition's name; case doesn't matter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub protocol: String,
    pub rule: Match,
}

impl FromStr for Route {
    type Err = String;

    /// `NAME:RULE`, e.g. `DLT:3490` or `MYPROTO:port=40000,src=10.0.0.0/8`.
    fn from_str(s: &str) -> Result<Route, String> {
        let (name, rule) = s.split_once(':').ok_or_else(|| format!("`{s}`: write NAME:RULE"))?;
        if name.trim().is_empty() {
            return Err(format!("`{s}`: no protocol name"));
        }
        Ok(Route { protocol: name.trim().to_owned(), rule: rule.parse()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dg(src: &str, dst: &str, sport: u16, port: u16, vlan: [u16; 2]) -> Datagram {
        let (s, d): (Prefix, Prefix) = (src.parse().unwrap(), dst.parse().unwrap());
        Datagram { src: s.addr, dst: d.addr, v6: s.v6, src_port: sport, dst_port: port, vlan, ..Datagram::default() }
    }

    #[test]
    fn rules_read_and_write_back() {
        for text in [
            "3490",
            "30000-30100",
            "*",
            "port=3490,src=10.0.0.0/8",
            "sport=50000,dst=fe80::1,vlan=5",
            "tcp=13400",
            "udp=30000-30100,src=10.0.0.0/8",
            "src=10.0.0.0/8,transport=tcp",
            "eth=0x88f7",
            "eth=0x88b5,src=02:00:00:00:00:01,dst=ff:ff:ff:ff:ff:ff,vlan=5",
            "eth=llc",
            "eth=llc,sap=0x42,dst=01:80:c2:00:00:00",
        ] {
            assert_eq!(text.parse::<Match>().unwrap().to_string(), text);
        }
        // The transport with the port is written in one key.
        assert_eq!("port=13400,transport=tcp".parse::<Match>().unwrap().to_string(), "tcp=13400");
        assert_eq!("port=13400,transport=tcp".parse::<Match>(), "tcp=13400".parse::<Match>());
        assert_eq!(
            "eth=35063,src=02-00-00-00-00-0A".parse::<Match>().unwrap().to_string(),
            "eth=0x88f7,src=02:00:00:00:00:0a"
        );
        assert_eq!("eth=LLC,sap=66".parse::<Match>().unwrap().to_string(), "eth=llc,sap=0x42");
        assert_eq!("port=40000".parse::<Match>().unwrap().to_string(), "40000");
        assert_eq!(" 1 , vlan = 7 ".parse::<Match>().unwrap().to_string(), "port=1,vlan=7");
        let r: Route = "DLTK:port=3491,dst=10.0.0.2".parse().unwrap();
        assert_eq!((r.protocol.as_str(), r.rule.to_string().as_str()), ("DLTK", "port=3491,dst=10.0.0.2"));
    }

    #[test]
    fn bad_rules_say_why() {
        let e = |s: &str| s.parse::<Match>().unwrap_err();
        assert_eq!(e("http"), "`http` isn't a port");
        assert_eq!(e("port=9-3"), "9-3: the first port is larger");
        assert_eq!(e("src=10.0.0.300"), "`10.0.0.300` isn't an IP address");
        assert_eq!(e("dst=10.0.0.0/33"), "/33 is longer than the address (32 bits)");
        assert_eq!(e("vlan=5000"), "VLAN id 5000 isn't 1 to 4094");
        assert_eq!(e("host=x"), "`host` isn't a rule key (port, udp, tcp, eth, sap, sport, src, dst, vlan, transport)");
        assert_eq!(e("udp=x"), "`x` isn't a port");
        assert_eq!(e("eth=ip"), "`ip` isn't an EtherType (0x88F7)");
        assert_eq!(
            e("eth=0x05DC"),
            "`0x05DC` isn't an EtherType (0x0600 and up; below is an 802.3 frame's length: eth=llc)"
        );
        assert_eq!(e("eth=llc,sap=0x100"), "`0x100` isn't a SAP (0x00 to 0xff)");
        assert_eq!(e("sap=0x42"), "a SAP is matched on 802.3 frames only: give eth=llc");
        assert_eq!(e("eth=0x88F7,sap=0x42"), "a SAP is matched on 802.3 frames only: give eth=llc");
        assert_eq!(e("eth=llc,3490"), "an Ethernet rule (eth=) can't have a port: it isn't IP");
        assert_eq!(e("eth=0x0800"), "0x0800 is IPv4, read by the transport: match IP by its ports (udp=, tcp=)");
        assert_eq!(e("eth=0x8100"), "0x8100 is a VLAN tag, read by the transport: match IP by its ports (udp=, tcp=)");
        assert_eq!(e("eth=0x88F7,3490"), "an Ethernet rule (eth=) can't have a port: it isn't IP");
        assert_eq!(e("eth=0x88F7,transport=udp"), "an Ethernet rule (eth=) can't have a transport: it isn't IP");
        assert_eq!(e("eth=0x88F7,src=10.0.0.1"), "an Ethernet rule (eth=) can't have an IP address: it isn't IP");
        assert_eq!(e("src=02:00:00:00:00:01"), "a MAC address is matched on Ethernet frames only: give eth=ETHERTYPE");
        assert_eq!(e("transport=sctp"), "`sctp` isn't a transport (udp, tcp)");
        assert_eq!(e(""), "an empty rule (write `*` for every datagram)");
        assert_eq!("3490".parse::<Route>().unwrap_err(), "`3490`: write NAME:RULE");
    }

    #[test]
    fn what_matches() {
        let d = dg("10.1.2.3", "192.168.0.9", 50000, 3490, [5, 0]);
        let m = |s: &str| s.parse::<Match>().unwrap().matches(&d);
        assert!(m("3490") && m("3000-4000") && m("*"));
        assert!(!m("3491"));
        assert!(m("src=10.0.0.0/8") && m("src=10.1.2.3") && !m("src=10.1.2.4") && !m("src=11.0.0.0/8"));
        assert!(m("dst=192.168.0.0/23") && !m("dst=192.168.2.0/23"));
        assert!(m("sport=50000") && !m("sport=1-100"));
        assert!(m("vlan=5") && !m("vlan=6"));
        assert!(m("transport=udp") && !m("transport=tcp"));
        let tcp = Datagram { tcp: true, ..d };
        assert!("3490".parse::<Match>().unwrap().matches(&tcp), "a rule without a transport: both");
        assert!("3490,transport=TCP".parse::<Match>().unwrap().matches(&tcp));
        assert!(!m("src=::1"), "IPv4 doesn't match an IPv6 rule");
        let v6 = dg("fe80::1", "fe80::2", 1, 2, [0, 0]);
        assert!("src=fe80::/10".parse::<Match>().unwrap().matches(&v6));
        assert!(!"vlan=1".parse::<Match>().unwrap().matches(&v6));
        // A transport named in one key.
        assert!(m("udp=3490") && !m("tcp=3490") && !m("udp=3491"));
        assert!("tcp=3490".parse::<Match>().unwrap().matches(&tcp));
        // Sent the other way: the reply of a request to 3490.
        let back = d.reversed();
        assert_eq!((back.src_port, back.dst_port, back.src, back.dst), (3490, 50000, d.dst, d.src));
        assert!("3490".parse::<Match>().unwrap().matches(&back.reversed()));
    }

    #[test]
    fn ethernet_rules_match_ethernet_frames_only() {
        let mut frame = Datagram { ethertype: 0x88F7, vlan: [5, 0], ..Datagram::default() };
        frame.src[..6].copy_from_slice(&[2, 0, 0, 0, 0, 1]);
        let m = |s: &str, d: &Datagram| s.parse::<Match>().unwrap().matches(d);
        assert!(m("eth=0x88F7", &frame) && m("eth=0x88F7,vlan=5", &frame));
        assert!(m("eth=0x88F7,src=02:00:00:00:00:01", &frame) && !m("eth=0x88F7,src=02:00:00:00:00:02", &frame));
        assert!(!m("eth=0x88F7,dst=02:00:00:00:00:01", &frame), "its destination isn't known");
        assert!(!m("eth=0x88F8", &frame) && !m("eth=0x88F7,vlan=6", &frame));
        // IP rules never match a frame that isn't IP, nor it IP.
        assert!(!m("*", &frame) && !m("vlan=5", &frame));
        let ip = dg("10.1.2.3", "192.168.0.9", 50000, 3490, [5, 0]);
        assert!(!m("eth=0x88F7", &ip));
        assert_eq!(mac_text(&frame.src).as_deref(), Some("02:00:00:00:00:01"));
        assert_eq!(mac_text(&frame.dst), None, "all zero: not known");
        assert_eq!(frame.describe(), "02:00:00:00:00:01 → ? EtherType 0x88f7 VLAN 5");
        // 802.3 frames: by their DSAP, never by an EtherType.
        let stp = Datagram { ethertype: 38, sap: 0x42, ..frame };
        assert!(m("eth=llc", &stp) && m("eth=llc,sap=0x42", &stp) && !m("eth=llc,sap=0x43", &stp));
        assert!(!m("eth=llc", &frame) && !m("eth=0x88F7", &stp) && !m("*", &stp));
        assert_eq!(stp.describe(), "02:00:00:00:00:01 → ? 802.3 length 38 DSAP 0x42 VLAN 5");
    }

    #[test]
    fn more_said_is_more_specific() {
        let s = |t: &str| t.parse::<Match>().unwrap().specificity();
        assert!(s("3490,src=10.0.0.0/8") > s("3490"));
        assert!(s("3490,src=10.0.0.0/16") > s("3490,src=10.0.0.0/8"));
        assert!(s("3490") > s("*"));
        assert!(s("udp=3490") > s("3490"), "a transport named is a condition");
        assert!(s("eth=0x88F7,vlan=5") > s("eth=0x88F7"));
        assert!(s("eth=llc,sap=0x42") > s("eth=llc"));
    }
}
