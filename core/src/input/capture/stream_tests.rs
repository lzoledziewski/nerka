//! TCP streams in captures, read through the whole reader (a pcap made
//! here): order, losses, mid-stream starts, connections and rules.

use super::super::tests::{dlt, eth, lines, pairs, pcap_file};
use super::super::{CaptureOptions, CaptureStats, from_bytes, route::Route};
use super::{MAX_HELD_PER_HALF, STREAM_TIMEOUT_SECS};
use crate::input::proto::Records;
use crate::input::{LogSource, SkipKind};

const SYN: u8 = 0x02;
const ACK: u8 = 0x10;
const PSH_ACK: u8 = 0x18;
const FIN_ACK: u8 = 0x11;
const RST: u8 = 0x04;

/// An IPv4 packet from 10.0.0.`src` to 10.0.0.`dst` carrying a TCP
/// segment.
fn segment(src: u8, dst: u8, sport: u16, dport: u16, seq: u32, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(&sport.to_be_bytes());
    t.extend_from_slice(&dport.to_be_bytes());
    t.extend_from_slice(&seq.to_be_bytes());
    t.extend_from_slice(&1u32.to_be_bytes());
    t.extend_from_slice(&[5 << 4, flags, 0xff, 0xff, 0, 0, 0, 0]);
    t.extend_from_slice(payload);
    let mut v = vec![0x45, 0];
    v.extend_from_slice(&((20 + t.len()) as u16).to_be_bytes());
    v.extend_from_slice(&[0, 1, 0, 0, 64, 6, 0, 0, 10, 0, 0, src, 10, 0, 0, dst]);
    v.extend_from_slice(&t);
    eth(0x0800, &v)
}

/// A DLT daemon (10.0.0.2:3490) sending `stream` to a client
/// (10.0.0.1:50000) in segments cut at `cuts`, after a handshake; each
/// frame a second apart. Returns the frames and the stream's first
/// sequence number.
fn daemon(isn: u32, stream: &[u8], cuts: &[usize]) -> Vec<(u32, Vec<u8>)> {
    let mut frames =
        vec![(0, segment(1, 2, 50000, 3490, 7, SYN, &[])), (0, segment(2, 1, 3490, 50000, isn, SYN | ACK, &[]))];
    let mut at = 0;
    let mut ends: Vec<usize> = cuts.to_vec();
    ends.push(stream.len());
    for (i, end) in ends.into_iter().enumerate() {
        let seq = isn.wrapping_add(1).wrapping_add(at as u32);
        frames.push((1 + i as u32, segment(2, 1, 3490, 50000, seq, PSH_ACK, &stream[at..end])));
        at = end;
    }
    frames
}

fn read(frames: &[(u32, Vec<u8>)], options: &CaptureOptions) -> (Records, CaptureStats) {
    from_bytes("t.pcap", pcap_file(1, frames), options).unwrap()
}

fn messages(n: usize) -> (Vec<(String, String)>, Vec<u8>) {
    let texts: Vec<(String, String)> = (0..n).map(|i| (format!("A{i}"), format!("message number {i}"))).collect();
    let stream = texts.iter().flat_map(|(a, t)| dlt(a, t)).collect();
    (texts, stream)
}

fn skips(f: &Records) -> Vec<(SkipKind, u64)> {
    f.info().skips.iter().map(|s| (s.kind, s.bytes)).collect()
}

/// Messages whole in a segment are read in place; one cut by a segment
/// is copied once whole, with the time of the segment that completes it.
#[test]
fn dlt_over_tcp_in_place_and_across_segments() {
    let (texts, stream) = messages(6);
    let one = dlt("A0", "message number 0").len();
    // Segments: two messages and a half, the rest of it and a part of the
    // next, then the rest.
    let cuts = [one * 2 + one / 2, one * 4 - 3];
    let (f, s) = read(&daemon(1000, &stream, &cuts), &CaptureOptions::default());
    assert_eq!(lines(&f), texts);
    assert_eq!(s.notes(), Vec::<String>::new());
    // Two messages crossed a segment's end: only they were copied.
    assert_eq!(f.side_bytes(), one * 2);
    assert!(f.line_text(2).unwrap().starts_with("1970-01-01 00:00:02.250000"), "the completing segment's time");
    assert!(f.line_text(1).unwrap().starts_with("1970-01-01 00:00:01.250000"));
}

/// Out of order, retransmitted and overlapping segments read as the
/// stream they carry; the sequence number wraps.
#[test]
fn out_of_order_retransmitted_overlapping_and_wrapping() {
    let (texts, stream) = messages(8);
    let isn = u32::MAX - 40;
    let cuts: Vec<usize> = (1..10).map(|i| i * stream.len() / 10).collect();
    let mut frames = daemon(isn, &stream, &cuts);
    let data = frames.split_off(2);
    // Every other segment swapped, the third sent twice, and one segment
    // that overlaps two others.
    let mut shuffled = Vec::new();
    for pair in data.chunks(2) {
        shuffled.extend(pair.iter().rev().cloned());
    }
    shuffled.insert(4, data[2].clone());
    let (a, b) = (cuts[4] - 5, cuts[5] + 5);
    let seq = isn.wrapping_add(1).wrapping_add(a as u32);
    shuffled.insert(1, (1, segment(2, 1, 3490, 50000, seq, PSH_ACK, &stream[a..b])));
    frames.extend(shuffled);
    let (f, s) = read(&frames, &CaptureOptions::default());
    assert_eq!(lines(&f), texts);
    assert_eq!((s.stream_gaps, s.msg_skipped), (0, 0));
}

/// A segment that never came: a gap, the message it cut dropped, and the
/// messages after it found again.
#[test]
fn a_lost_segment_is_a_gap_and_reading_resumes() {
    let (texts, stream) = messages(10);
    let one = dlt("A0", "message number 0").len();
    let cuts = [one * 3 + 7, one * 5 + 2];
    let mut frames = daemon(5, &stream, &cuts);
    frames.remove(3); // the second data segment
    let (f, s) = read(&frames, &CaptureOptions::default());
    // Message 3 lost its middle, 4 lost all, 5 its start.
    let mut want = texts.clone();
    want.drain(3..6);
    assert_eq!(lines(&f), want);
    assert_eq!((s.stream_gaps, s.stream_gap_bytes), (1, (cuts[1] - cuts[0]) as u64));
    let lost = (cuts[1] - cuts[0]) as u64;
    assert_eq!(
        skips(&f),
        [(SkipKind::NotMessages, 7), (SkipKind::StreamGap, lost), (SkipKind::NotMessages, (one - 2) as u64)]
    );
    assert!(s.notes().contains(&format!("1 gap in TCP streams: {} bytes the capture never saw", cuts[1] - cuts[0])));
    assert!(f.info().skips[0].detail.ends_with("a message cut by bytes the capture lost"));
    let gap = &f.info().skips[1];
    assert!(gap.detail.starts_with("DLT 10.0.0.2:3490 → 10.0.0.1:50000 TCP stream 0: "), "{}", gap.detail);
    assert_eq!(gap.line, Some(3), "the first line after it");
}

/// A capture that joins a connection in the middle of a message finds
/// the next one.
#[test]
fn joined_mid_stream() {
    let (texts, stream) = messages(5);
    let one = dlt("A0", "message number 0").len();
    let frames = vec![
        (1, segment(2, 1, 3490, 50000, 77, PSH_ACK, &stream[one / 2..one * 3])),
        (2, segment(2, 1, 3490, 50000, 77 + (one * 3 - one / 2) as u32, PSH_ACK, &stream[one * 3..])),
    ];
    let (f, _) = read(&frames, &CaptureOptions::default());
    assert_eq!(lines(&f), texts[1..]);
    assert_eq!(skips(&f), [(SkipKind::NotMessages, (one - one / 2) as u64)]);
}

/// Both directions of a connection are read by the server's port, and a
/// new SYN on the same ports is a new connection (`net.stream`).
#[test]
fn directions_and_connections() {
    let ask = dlt("ASK", "from the client");
    let answer = dlt("ANS", "from the daemon");
    let mut frames = Vec::new();
    for (round, isn) in [(0u32, 100u32), (1, 9000)] {
        let t = round * 10;
        frames.push((t, segment(1, 2, 50000, 3490, isn, SYN, &[])));
        frames.push((t, segment(2, 1, 3490, 50000, 500, SYN | ACK, &[])));
        frames.push((t + 1, segment(1, 2, 50000, 3490, isn + 1, PSH_ACK, &ask)));
        frames.push((t + 2, segment(2, 1, 3490, 50000, 501, PSH_ACK, &answer)));
        frames.push((t + 3, segment(1, 2, 50000, 3490, isn + 1 + ask.len() as u32, FIN_ACK, &[])));
        frames.push((t + 3, segment(2, 1, 3490, 50000, 501 + answer.len() as u32, FIN_ACK, &[])));
    }
    // A retransmission after the close isn't read again.
    frames.push((25, segment(2, 1, 3490, 50000, 501, PSH_ACK, &answer)));
    let (f, s) = read(&frames, &CaptureOptions::default());
    let one = pairs(&[("ASK", "from the client"), ("ANS", "from the daemon")]);
    assert_eq!(lines(&f), [one.clone(), one].concat());
    assert_eq!(s.notes(), Vec::<String>::new());
    let field = |line: u64, name: &str| {
        let id = f.schema().iter().position(|d| d.name == name).unwrap();
        f.field(line, id).map(|v| match v {
            crate::FieldValue::Str(s) => String::from_utf8_lossy(&s).into_owned(),
            crate::FieldValue::U64(n) => n.to_string(),
            crate::FieldValue::F64(x) => x.to_string(),
        })
    };
    assert_eq!(field(0, "net.transport").as_deref(), Some("TCP"));
    assert_eq!((field(0, "net.sport"), field(0, "net.port")), (Some("50000".into()), Some("3490".into())));
    assert_eq!((field(1, "net.sport"), field(1, "net.port")), (Some("3490".into()), Some("50000".into())));
    let streams: Vec<Option<String>> = (0..4).map(|l| field(l, "net.stream")).collect();
    assert_eq!(streams, [Some("0".into()), Some("0".into()), Some("1".into()), Some("1".into())]);
}

/// A rule without a transport reads both; `transport=` picks one; TCP to
/// no protocol is counted by the server's port.
#[test]
fn rules_and_transports() {
    let (_, stream) = messages(2);
    let mut frames = daemon(1, &stream, &[]);
    frames.push((5, segment(2, 1, 3490, 3490, 0, 0, &[]))); // padding: no payload
    let udp = super::super::tests::ipv4(17, 9, 0, &super::super::tests::udp(3490, &dlt("UDP", "datagram")));
    frames.push((6, eth(0x0800, &udp)));
    let both = read(&frames, &CaptureOptions::default()).0;
    assert_eq!(both.line_count(), 3);
    let only = |rule: &str| {
        let o = CaptureOptions { routes: vec![format!("DLT:{rule}").parse::<Route>().unwrap()], ..Default::default() };
        read(&frames, &o)
    };
    let (f, s) = only("3490,transport=udp");
    assert_eq!(lines(&f), pairs(&[("UDP", "datagram")]));
    assert_eq!(s.notes(), ["1 TCP segment on ports no protocol reads: not read (3490: 1)"]);
    let (f, _) = only("3490,transport=tcp");
    assert_eq!(f.line_count(), 2);
    // A protocol that can't read a stream (syslog) isn't given one.
    let o = CaptureOptions {
        routes: vec!["syslog:*".parse().unwrap()],
        disabled: vec!["DLT".into()],
        ..Default::default()
    };
    let (_, s) = read(&frames, &o);
    assert_eq!(s.unrouted_tcp.values().sum::<u64>(), 1);
}

/// Held bytes don't wait forever: past the timeout, or past the bound on
/// what a half-stream may hold, what is missing is a gap.
#[test]
fn bounds_on_waiting() {
    let (texts, stream) = messages(4);
    let one = dlt("A0", "message number 0").len();
    let mut frames = daemon(1, &stream, &[one, one * 2, one * 3]);
    frames.remove(3); // message 1 never comes
    // Message 2 arrives early; message 3 long after the timeout.
    let late = frames.last_mut().unwrap();
    late.0 += STREAM_TIMEOUT_SECS + 5;
    let (f, s) = read(&frames, &CaptureOptions::default());
    let mut want = texts.clone();
    want.remove(1);
    assert_eq!(lines(&f), want);
    assert_eq!(s.stream_gaps, 1);
    assert!(f.line_text(1).unwrap().starts_with(&format!("1970-01-01 00:00:{:02}", 4 + STREAM_TIMEOUT_SECS + 5)));

    // More early bytes than a half-stream may hold.
    let big = dlt("BIG", &"x".repeat(60_000));
    let n = MAX_HELD_PER_HALF / big.len() + 3;
    let stream: Vec<u8> = std::iter::repeat_n(big.clone(), n + 1).flatten().collect();
    let cuts: Vec<usize> = (1..=n).map(|i| i * big.len()).collect();
    let mut frames = daemon(1, &stream, &cuts);
    frames.remove(2); // the first message
    let (f, s) = read(&frames, &CaptureOptions::default());
    assert_eq!((f.line_count(), s.stream_gaps), (n as u64, 1));
}

/// A reset, and the end of the capture, inside a message: its bytes are
/// skipped, with why.
#[test]
fn cut_by_a_reset_or_the_end() {
    let (_, stream) = messages(2);
    let one = dlt("A0", "message number 0").len();
    let mut frames = daemon(1, &stream[..one + 5], &[]);
    let (f, _) = read(&frames, &CaptureOptions::default());
    assert_eq!(f.line_count(), 1);
    let s = &f.info().skips[0];
    assert_eq!((s.kind, s.bytes), (SkipKind::NotMessages, 5));
    assert!(s.detail.ends_with("the capture ends inside a message"), "{}", s.detail);
    frames.push((9, segment(2, 1, 3490, 50000, 2 + (one + 5) as u32, RST, &[])));
    let (f, _) = read(&frames, &CaptureOptions::default());
    assert!(f.info().skips[0].detail.ends_with("the connection was reset inside a message"));
}

/// SOME/IP over TCP, and a definition with a length framing over TCP.
#[test]
fn other_protocols_over_tcp() {
    use crate::input::proto::someip::encode;
    let msgs: Vec<u8> = (0..3).flat_map(|i| encode(0x1234, 1, 1, i, 0, 0, &[i as u8; 40])).collect();
    let mut frames = vec![(0, segment(1, 2, 50000, 30501, 0, SYN, &[]))];
    for (i, part) in msgs.chunks(25).enumerate() {
        frames.push((1 + i as u32, segment(1, 2, 50000, 30501, 1 + i as u32 * 25, PSH_ACK, part)));
    }
    let o = CaptureOptions { someip_udp_ports: vec![30501], ..Default::default() };
    let (f, s) = read(&frames, &o);
    assert_eq!((f.line_count(), s.msg_skipped), (3, 0));
    assert_eq!(f.protocols(), ["SOMEIP"]);
}

/// A DLT daemon's serial header (`DLS\x01`) in front of each message.
#[test]
fn serial_headers() {
    let (texts, plain) = messages(3);
    let mut stream = Vec::new();
    for (a, t) in &texts {
        stream.extend_from_slice(b"DLS\x01");
        stream.extend(dlt(a, t));
    }
    let (f, s) = read(&daemon(1, &stream, &[3, 30, 50]), &CaptureOptions::default());
    assert_eq!(lines(&f), texts);
    assert_eq!(s.msg_skipped, 0);
    assert!(plain.len() < stream.len());
}

/// Review 2026-12-19: held segments released at once don't recurse once
/// each (a window of 3,000 overflowed the stack).
#[test]
fn a_long_run_of_held_segments_is_released_without_recursion() {
    let (texts, stream) = messages(1000);
    let isn = 1000u32;
    let mut frames =
        vec![(0, segment(1, 2, 50000, 3490, 7, SYN, &[])), (0, segment(2, 1, 3490, 50000, isn, SYN | ACK, &[]))];
    // Every byte its own segment, the first one last, all in one second.
    for i in (1..stream.len()).chain([0]) {
        let seq = isn.wrapping_add(1).wrapping_add(i as u32);
        frames.push((1, segment(2, 1, 3490, 50000, seq, PSH_ACK, &stream[i..i + 1])));
    }
    let (f, _) = read(&frames, &CaptureOptions::default());
    assert_eq!(lines(&f), texts);
}
