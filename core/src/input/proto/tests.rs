//! The protocol layer on its own; captures with several protocols are
//! tested in `capture/tests.rs`.

use super::someip::{SomeIp, encode};
use super::*;

const AT: Origin<'static> = Origin { secs: 0, usecs: 0, channel: NO_CHANNEL };

fn split(p: &dyn Protocol, datagram: &[u8]) -> (Vec<usize>, usize) {
    let mut found = Vec::new();
    let skipped = p.split(datagram, &mut found);
    (found, skipped)
}

#[test]
fn someip_messages_back_to_back() {
    let a = encode(0x1234, 0x8001, 1, 2, 0x02, 0, &[0xaa; 5]);
    let b = encode(0x1234, 0x0001, 1, 3, 0x00, 0, &[]);
    let datagram = [a.clone(), b.clone(), vec![0xff; 3]].concat();
    assert_eq!(split(&SomeIp, &datagram), (vec![0, a.len()], 3));
    // A length past the datagram's end, or another protocol version: no message.
    let mut cut = a.clone();
    cut.truncate(a.len() - 1);
    assert_eq!(split(&SomeIp, &cut), (vec![], cut.len()));
    let mut v2 = a.clone();
    v2[12] = 2;
    assert_eq!(split(&SomeIp, &v2), (vec![], v2.len()));

    let mut out = Vec::new();
    SomeIp.render(&datagram[a.len()..], &AT, &mut out);
    assert_eq!(String::from_utf8(out).unwrap(), "0x1234\t0x0001\t0x0001\t0x0003\tREQUEST\tE_OK\t[0]");
    let num = |id| SomeIp.field(&a, &AT, id);
    assert_eq!((num(0), num(7)), (Some(FieldValue::U64(0x1234)), Some(FieldValue::U64(5))));
    assert_eq!(SomeIp.level(&encode(1, 2, 3, 4, 0x80, 0x06, &[]), &AT), Some(Level::Error), "E_TIMEOUT");
}

/// Service discovery: flags, entries by name (TTL 0: the stop / nack
/// form), their options; something malformed shows as hex.
#[test]
fn someip_sd_entries_and_options() {
    use super::someip::{sd, sd_entry, sd_ipv4};
    let text = |m: &[u8], id: FieldId| match SomeIp.field(m, &AT, id) {
        Some(FieldValue::Str(b)) => String::from_utf8_lossy(&b).into_owned(),
        Some(FieldValue::U64(n)) => n.to_string(),
        v => format!("{v:?}"),
    };
    let field = |name: &str| SomeIp.schema().iter().position(|d| d.name == name).unwrap();
    let ep = sd_ipv4(0x04, [10, 0, 0, 5], 0x11, 30501);
    let mc = sd_ipv4(0x14, [239, 0, 0, 1], 0x11, 30490);
    let mut config = vec![0, 0, 0x01, 0, 3];
    config.extend_from_slice(b"a=b");
    config.extend_from_slice(&[1, b'c', 0]);
    config[1] = (config.len() - 3) as u8;
    let entries = [
        sd_entry(0x01, 0x1234, 0x0001, 1, 3, 5, (0, 1)),
        sd_entry(0x01, 0x1235, 0x0001, 1, 0, 0, (0, 0)),
        sd_entry(0x06, 0x1234, 0x0001, 1, 0xff_ffff, 0x0010, (1, 2)),
        sd_entry(0x07, 0x1234, 0x0001, 1, 0, 0x0010, (0, 0)),
        sd_entry(0x00, 0xffff, 0xffff, 0xff, 3, 0xffff_ffff, (5, 1)),
        sd_entry(0x42, 1, 2, 3, 4, 0, (0, 0)),
    ];
    let m = encode(0xffff, 0x8100, 0, 1, 0x02, 0, &sd(0xc0, &entries, &[ep, mc, config]));
    let shown = "reboot unicast: OfferService 0x1234.0x0001 v1.5 ttl 3 udp 10.0.0.5:30501; \
        StopOfferService 0x1235.0x0001 v1.0; \
        SubscribeEventgroup 0x1234.0x0001 eg 0x0010 v1 ttl forever multicast udp 239.0.0.1:30490 config a=b,c; \
        SubscribeEventgroupNack 0x1234.0x0001 eg 0x0010 v1; \
        FindService 0xffff.0xffff v255.4294967295 ttl 3 option 5?; \
        entry 0x42 0x0001.0x0002 eg 0x0000 v3 ttl 4";
    assert_eq!(text(&m, field("sd")), shown);
    assert_eq!(text(&m, field("payload")), format!("SD {shown}"));
    assert_eq!(text(&m, field("sd.reboot")), "1");
    let m = encode(0xffff, 0x8100, 0, 1, 0x02, 0, &sd(0x40, &[], &[]));
    assert_eq!((text(&m, field("sd")), text(&m, field("sd.reboot"))), ("unicast:".into(), "0".into()));
    // Not SD: no SD fields; SD cut short: its bytes, said so.
    let other = encode(0x1234, 1, 0, 1, 0x02, 0, &[0xc0; 12]);
    assert_eq!((SomeIp.field(&other, &AT, field("sd")), SomeIp.field(&other, &AT, field("sd.reboot"))), (None, None));
    let cut = encode(0xffff, 0x8100, 0, 1, 0x02, 0, &[0xc0, 0, 0, 0, 0, 0, 0, 16, 1]);
    assert_eq!(text(&cut, field("payload")), "SD malformed [9] c0 00 00 00 00 00 00 10 01");
    assert_eq!(SomeIp.field(&cut, &AT, field("sd")), None);
}

/// SOME/IP-TP: a segment says where its data goes; the whole message has
/// its own type and length.
#[test]
fn someip_tp_segments_join() {
    use super::someip::tp_segments;
    let payload: Vec<u8> = (0..100u8).collect();
    let segs = tp_segments(0x1234, 0x8001, 0, 9, 0x02, &payload, 32);
    assert_eq!(segs.len(), 4);
    let s: Vec<SegmentOf<'_>> = segs.iter().map(|m| SomeIp.segment(m).expect("a segment")).collect();
    assert_eq!(
        s.iter().map(|s| (s.offset, s.more, s.data.len())).collect::<Vec<_>>(),
        [(0, true, 32), (32, true, 32), (64, true, 32), (96, false, 4)]
    );
    assert!(s.iter().all(|x| x.key == s[0].key));
    assert_ne!(SomeIp.segment(&tp_segments(0x1234, 0x8001, 0, 10, 0x02, &payload, 32)[0]).unwrap().key, s[0].key);
    let whole = SomeIp.join(s[0].head, &payload).unwrap();
    assert_eq!(whole, encode(0x1234, 0x8001, 0, 9, 0x02, 0, &payload));
    assert_eq!(SomeIp.segment(&whole), None);
    assert_eq!(SomeIp.segment(&encode(1, 2, 3, 4, 0x22, 0, &[0, 0])), None, "too short for the TP header");
}

#[test]
fn framed_entries_keep_every_part() {
    let f = Framed::new(12345, true, 2, 77, 9, -1).unwrap();
    assert_eq!((f.offset(), f.in_side(), f.proto(), f.origin(), f.secs, f.usecs), (12345, true, 2, 77, 9, -1));
    assert_eq!(size_of::<Framed>(), 16);
}

/// Several protocols: shared columns, `proto` first, every protocol's
/// fields once (`type` and `payload` are DLT's and SOME/IP's alike).
#[test]
fn a_view_of_several_protocols_unites_their_fields() {
    let protos: Vec<Arc<dyn Protocol>> =
        vec![Arc::new(crate::input::dlt::Dlt::default()), Arc::new(SomeIp), Arc::new(syslog::Syslog)];
    let v = View::new(&protos, &[0, 1], false);
    assert!(v.mixed);
    let names: Vec<&str> = v.schema.iter().map(|d| d.name.as_ref()).collect();
    assert_eq!(&names[..3], ["proto", "ecu", "apid"]);
    for (i, name) in names.iter().enumerate() {
        assert_eq!(names.iter().position(|n| n == name), Some(i), "{name} once");
    }
    let ty = names.iter().position(|n| *n == "type").unwrap();
    assert!(v.fields[0][ty].is_some() && v.fields[1][ty].is_some() && v.fields[2][ty].is_none());
    let service = names.iter().position(|n| *n == "service").unwrap();
    assert!(v.fields[0][service].is_none() && v.fields[1][service].is_some());
    // One protocol: its own columns, `proto` last (DLT's field ids stay).
    let one = View::new(&protos, &[0], false);
    assert!(!one.mixed);
    assert_eq!(one.proto_field, one.schema.len() - 1);
    assert_eq!(one.columns, crate::input::dlt::COLUMNS);
    // A capture's `net.*` fields come after them: DLT's ids still stay.
    let net = View::new(&protos, &[0], true);
    assert_eq!(net.proto_field, one.proto_field);
    assert_eq!(net.net, Some(one.schema.len()));
    assert_eq!(net.schema[one.schema.len()..], NET_FIELDS);
}
