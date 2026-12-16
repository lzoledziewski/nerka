use super::*;

const DLT: &str = include_str!("../../../../../examples/protocols/dlt.ksy");

fn load(text: &str) -> KsyProtocol {
    KsyProtocol::parse(text).unwrap_or_else(|e| panic!("{e}"))
}

fn error(text: &str) -> (usize, usize, String) {
    match KsyProtocol::parse(text) {
        Ok(_) => panic!("should fail"),
        Err(e) => (e.line, e.col, e.message),
    }
}

const AT: Origin<'static> = Origin { secs: 1, usecs: 2, channel: b"CH\0\0" };

fn field(p: &KsyProtocol, msg: &[u8], name: &str) -> Option<String> {
    let id = p.schema().iter().position(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}"));
    p.field(msg, &AT, id).map(|v| match v {
        FieldValue::Str(s) => String::from_utf8_lossy(&s).into_owned(),
        FieldValue::U64(v) => v.to_string(),
        FieldValue::F64(v) => format!("{v}"),
    })
}

fn render(p: &KsyProtocol, msg: &[u8]) -> String {
    let mut out = Vec::new();
    p.render(msg, &AT, &mut out);
    String::from_utf8_lossy(&out).into_owned()
}

/// A DLT message: WEID, WTMS and an extended header (verbose log, warn).
fn dlt_message() -> Vec<u8> {
    let mut m = vec![0x20 | 0x01 | 0x04 | 0x10, 7, 0, 0];
    m.extend_from_slice(b"ECU1");
    m.extend_from_slice(&123_456u32.to_be_bytes());
    m.extend_from_slice(&[(3 << 4) | 0x01, 1]);
    m.extend_from_slice(b"NAV\0CTX1");
    m.extend_from_slice(&[0xde, 0xad]);
    let len = m.len() as u16;
    m[2..4].copy_from_slice(&len.to_be_bytes());
    m
}

#[test]
fn the_dlt_definition_reads_a_message() {
    let p = load(DLT);
    assert_eq!(p.name(), "DLTK");
    let names: Vec<&str> = p.schema().iter().map(|f| f.name.as_ref()).collect();
    assert_eq!(names, ["ecu", "apid", "ctid", "type", "mcnt", "tmsp", "seid", "mid", "mode", "payload"]);
    let m = dlt_message();
    assert_eq!(field(&p, &m, "ecu").as_deref(), Some("ECU1"));
    assert_eq!(field(&p, &m, "apid").as_deref(), Some("NAV"));
    assert_eq!(field(&p, &m, "ctid").as_deref(), Some("CTX1"));
    assert_eq!(field(&p, &m, "type").as_deref(), Some("log"));
    assert_eq!(field(&p, &m, "mcnt").as_deref(), Some("7"));
    assert_eq!(field(&p, &m, "tmsp").as_deref(), Some("123456"));
    assert_eq!(field(&p, &m, "seid"), None);
    assert_eq!(field(&p, &m, "mid"), None);
    assert_eq!(field(&p, &m, "mode").as_deref(), Some("verbose"));
    assert_eq!(field(&p, &m, "payload").as_deref(), Some("<undecoded> de ad"));
    assert_eq!(p.level(&m, &AT), Some(Level::Warn));
    assert_eq!(p.uptime(&m, &AT), Some(12.3456));
    // One argument announced, two bytes: native DLT shows the same.
    assert_eq!(render(&p, &m), "12.3456\tECU1\tNAV\tCTX1\twarn\t<undecoded> de ad");
    let mut found = Vec::new();
    let two = [m.clone(), m.clone(), vec![1, 2]].concat();
    assert_eq!(p.split(&two, &mut found), 2);
    assert_eq!(found, [0, m.len()]);
}

#[test]
fn missing_fields_and_the_containers_ecu() {
    let p = load(DLT);
    // Non-verbose, no extended header, no ECU id, MSBF: a message id.
    let m = [0x20 | 0x02, 0, 0, 10, 0, 0, 0x01, 0x02, 0xaa, 0xbb];
    assert_eq!(field(&p, &m, "ecu").as_deref(), Some("CH"));
    assert_eq!(field(&p, &m, "apid"), None);
    assert_eq!(field(&p, &m, "type"), None);
    assert_eq!(field(&p, &m, "mid").as_deref(), Some("258"));
    assert_eq!(field(&p, &m, "mode").as_deref(), Some("non-verbose"));
    assert_eq!(p.level(&m, &AT), None);
    assert_eq!(render(&p, &m), "\tCH\t\t\t\t[258] aa bb");
    // Little-endian payload: the id the other way round.
    let le = [0x20, 0, 0, 8, 0x02, 0x01, 0, 0];
    assert_eq!(field(&p, &le, "mid").as_deref(), Some("258"));
}

#[test]
fn split_stops_at_what_isnt_a_message() {
    let p = load(DLT);
    let mut found = Vec::new();
    // Version 2.
    assert_eq!(p.split(&[0x40, 0, 0, 4], &mut found), 4);
    // LEN too short for its own header (WEID wants 8 bytes).
    assert_eq!(p.split(&[0x24, 0, 0, 6, 0, 0], &mut found), 6);
    // LEN past the datagram.
    assert_eq!(p.split(&[0x20, 0, 0, 9, 0], &mut found), 5);
    assert!(found.is_empty());
    assert_eq!(p.split(&[0x20, 0, 0, 4], &mut found), 0);
    assert_eq!(found, [0]);
}

#[test]
fn positions_are_memoized_per_flag_byte_and_stay_right() {
    let p = load(DLT);
    // Every htyp with UEH, in a scrambled order, twice: the second round
    // reads from the tables the first one filled.
    for _ in 0..2 {
        for k in 0..32u8 {
            let flags = (k * 7) % 32;
            let htyp = 0x20 | 0x01 | (flags & 0x1e);
            let mut m = vec![htyp, 0, 0, 0];
            let ecu = htyp & 0x04 != 0;
            if ecu {
                m.extend_from_slice(b"E\0\0\0");
            }
            if htyp & 0x08 != 0 {
                m.extend_from_slice(&9u32.to_be_bytes());
            }
            if htyp & 0x10 != 0 {
                m.extend_from_slice(&5u32.to_be_bytes());
            }
            m.extend_from_slice(&[0x41, 0]);
            m.extend_from_slice(b"AP\0\0CT\0\0");
            let len = m.len() as u16;
            m[2..4].copy_from_slice(&len.to_be_bytes());
            assert_eq!(field(&p, &m, "apid").as_deref(), Some("AP"), "htyp {htyp:#x}");
            assert_eq!(field(&p, &m, "ecu").as_deref(), Some(if ecu { "E" } else { "CH" }));
            assert_eq!(field(&p, &m, "seid"), (htyp & 0x08 != 0).then(|| "9".to_owned()));
            assert_eq!(p.level(&m, &AT), Some(Level::Info));
        }
    }
}

/// A definition with only a structure and its own fields.
fn small(seq: &str, fields: &str) -> String {
    format!(
        "meta:\n  id: t\n  endian: le\nseq:\n{seq}\n-nerka:\n  name: T\n  framing: datagram\n  fields:\n{fields}\n  columns: [x]\n"
    )
}

#[test]
fn numbers_bits_and_strings() {
    let text = small(
        "  - { id: a, type: s2 }\n  - { id: b, type: u2be }\n  - { id: hi, type: b3 }\n  - { id: flag, type: b1 }\n  - { id: lo, type: b4 }\n  - { id: s, type: strz, encoding: ASCII }\n  - { id: rest, size-eos: true }",
        "    x: a\n    b: b\n    hi: hi\n    flag: flag\n    lo: lo\n    s: s\n    rest: rest\n    n: rest.length",
    );
    let p = load(&text);
    let m = [0xfe, 0xff, 0x01, 0x02, 0b1011_0110, b'h', b'i', 0, b'z', b'z'];
    assert_eq!(field(&p, &m, "x").as_deref(), Some(&*(-2i64 as u64).to_string()));
    assert_eq!(field(&p, &m, "b").as_deref(), Some("258"));
    assert_eq!(field(&p, &m, "hi").as_deref(), Some("5"));
    assert_eq!(field(&p, &m, "flag").as_deref(), Some("1"));
    assert_eq!(field(&p, &m, "lo").as_deref(), Some("6"));
    assert_eq!(field(&p, &m, "s").as_deref(), Some("hi"));
    assert_eq!(field(&p, &m, "rest").as_deref(), Some("zz"));
    assert_eq!(field(&p, &m, "n").as_deref(), Some("2"));
    let mut found = Vec::new();
    assert_eq!(p.split(&m, &mut found), 0);
    assert_eq!(found, [0]);
    // No terminator for the string: not a message.
    assert_eq!(p.split(&m[..7], &mut Vec::new()), 7);
}

/// A value instance's `enum` names its value (it was taken and dropped);
/// such a value isn't memoized as a plain number.
#[test]
fn value_instances_with_an_enum() {
    let text = small("  - { id: sid, type: u1 }\n  - { id: req, type: u1 }", "    x: { from: base, kind: name }\n    n: base.to_i\n    neg: neg")
        .replace(
            "seq:",
            "instances:\n  base: { value: 'sid == 0x7f ? req : sid & 0xbf', enum: svc }\n  neg: { value: 'base.to_i == 0x22 and sid == 0x7f' }\nenums:\n  svc: { 0x22: read, 0x10: session }\nseq:",
        );
    let p = load(&text);
    assert_eq!(field(&p, &[0x62, 0], "x").as_deref(), Some("read"));
    assert_eq!(field(&p, &[0x7f, 0x10], "x").as_deref(), Some("session"));
    assert_eq!(field(&p, &[0x7f, 0x10], "n").as_deref(), Some("16"));
    assert_eq!(field(&p, &[0x7f, 0x22], "neg").as_deref(), Some("1"));
    assert_eq!(field(&p, &[0x31, 0], "x").as_deref(), Some("49"), "no label: its number, as an attribute's");
    let bad = text.replace("enum: svc", "enum: nope");
    let Err(e) = KsyProtocol::parse(&bad) else { panic!("loaded") };
    assert!(e.to_string().contains("there is no enum `nope` here"), "{e}");
}

/// `pair:` says which messages are requests and answers, and their key.
#[test]
fn pairing_is_read() {
    let base = small("  - { id: kind, type: u1 }\n  - { id: id, type: u1 }", "    x: kind");
    let with = |pair: &str| format!("{base}  pair:\n{pair}");
    let ok = with(
        "    request: { if: 'kind == 1', key: id }\n    answer: { if: 'kind != 1', key: id, last: 'kind != 3', outcome: { from: kind, map: { 2: good } } }\n",
    );
    let p = load(&ok);
    assert!(p.pairs());
    let at = Origin { secs: 0, usecs: 0, channel: NO_CHANNEL };
    assert_eq!(p.pair_role(&[1, 7], &at), Some(PairRole { key: b"7".to_vec(), answer: None }));
    let answer = |last, outcome: Option<&str>| Some(Answer { last, outcome: outcome.map(str::to_owned) });
    assert_eq!(p.pair_role(&[2, 7], &at).map(|r| r.answer), Some(answer(true, Some("good"))));
    assert_eq!(
        p.pair_role(&[3, 7], &at).map(|r| r.answer),
        Some(answer(false, None)),
        "not in the map: none, as a field's"
    );
    assert!(!load(&base).pairs());
    for (pair, says) in [
        ("    request: { if: 'kind == 1', key: id }\n", "pair needs `answer`"),
        ("    request: { if: 'kind == 1' }\n    answer: { if: 'true', key: id }\n", "request needs `key`"),
        (
            "    request: { if: 'kind == 1', key: id, by: x }\n    answer: { if: 'true', key: id }\n",
            "`by` isn't read in request",
        ),
        (
            "    request: { if: 'kind == 1', key: id }\n    answer: { if: 'true', key: id }\n    timeout: 1\n",
            "`timeout` isn't read in pair",
        ),
    ] {
        let Err(e) = KsyProtocol::parse(&with(pair)) else { panic!("{pair}: loaded") };
        assert!(e.to_string().contains(says), "{pair}: {e}");
    }
    let clash = ok.replace("    x: kind\n", "    x: kind\n    rt: id\n");
    let Err(e) = KsyProtocol::parse(&clash) else { panic!("loaded") };
    assert!(e.to_string().contains("`rt` is a field pairing adds"), "{e}");
}

#[test]
fn contents_valid_and_instances() {
    let text = small(
        "  - { id: magic, contents: [0xca, 0xfe] }\n  - { id: kind, type: u1, valid: { any-of: [1, 2] } }\n  - { id: off, type: u1 }",
        "    x: kind\n    at: at\n    ok: ok",
    )
    .replace("seq:", "instances:\n  at: { pos: off, type: u2be }\n  ok: { value: 'kind == 1 ? \"one\" : \"two\"' }\nseq:");
    let p = load(&text);
    let m = [0xca, 0xfe, 2, 4, 0x12, 0x34];
    assert_eq!(field(&p, &m, "at").as_deref(), Some("4660"));
    assert_eq!(field(&p, &m, "ok").as_deref(), Some("two"));
    assert_eq!(p.split(&m, &mut Vec::new()), 0);
    assert_eq!(p.split(&[0xca, 0xfe, 3, 0], &mut Vec::new()), 4, "kind 3 isn't valid");
    assert_eq!(p.split(&[0xca, 0xff, 1, 0], &mut Vec::new()), 4, "wrong magic");
    // An instance outside the message has no value.
    assert_eq!(field(&p, &[0xca, 0xfe, 1, 9], "at"), None);
}

#[test]
fn errors_say_where() {
    assert_eq!(error("meta: { id: x }\nseq: []\n").2, "a definition needs a `-nerka:` section");
    let base = small("  - { id: x, type: u1 }", "    x: x");
    assert_eq!(error(&base.replace("type: u1 }", "type: u1, process: zlib }")).2, "process isn't read yet");
    assert_eq!(error(&base.replace("type: u1", "type: nope")), (5, 5, "there is no type `nope` here".into()));
    assert_eq!(
        error(&base.replace("type: u1", "type: u2").replace("  endian: le\n", "")).2.as_str(),
        "`x` needs an endianness: `meta: endian`, or a type like u2be"
    );
    assert_eq!(error(&base.replace("x: x", "x: x +")), (10, 11, "expected a value".into()));
    assert_eq!(error(&base.replace("x: x", "x: y")).2, "`y` isn't an attribute or instance of `root`");
    assert_eq!(error(&base.replace("name: T", "name: SomeIP")).2, "`SomeIP` is a native protocol's name");
    assert_eq!(error(&base.replace("    x: x", "    raw: x")).2, "`raw` is a name NFD has already");
    assert_eq!(error(&base.replace("    x: x", "    net.src: x")).2, "`net.src`: `net.` fields are the capture's own");
    assert_eq!(error(&base.replace("columns: [x]", "columns: [y]")).2, "there is no field `y`; give `from:`");
    // Review 2026-11-08 R11: `decimals` on a column that names a field.
    assert_eq!(
        error(&base.replace("columns: [x]", "columns: [{ name: x, decimals: 2 }]")),
        (
            11,
            24,
            "column `x` shows the field `x` and takes only `width`; `decimals` needs a value of its own: give `from:`"
                .into()
        )
    );
    assert_eq!(
        error(&base.replace("columns: [x]", "columns: [{ name: y, width: 4, decimals: 2 }]")).2,
        "column `y` needs `from:` (no field is named `y`)"
    );
    assert_eq!(error(&base.replace("seq:", "params: []\nseq:")).2, "params aren't read yet");
    assert_eq!(error(&base.replace("type: u1 }", "type: u1, enum: nope }")).2, "there is no enum `nope` here");
    let recursive = "meta: { id: r }\nseq:\n  - { id: a, type: n }\ntypes:\n  n:\n    seq:\n      - { id: b, type: n }\n-nerka: { name: R, framing: datagram, columns: [{ name: c, from: a }] }\n";
    assert!(error(recursive).2.contains("contains itself"));
}

#[test]
fn circular_instances_have_no_value() {
    let text = small("  - { id: x, type: u1 }", "    x: x\n    a: a")
        .replace("seq:", "instances:\n  a: { value: b + 1 }\n  b: { value: a + 1 }\nseq:");
    let p = load(&text);
    assert_eq!(field(&p, &[1], "a"), None);
    assert_eq!(field(&p, &[1], "x").as_deref(), Some("1"));
}

#[test]
fn broken_definitions_and_messages_never_panic() {
    let mut seed = 0x0123_4567_89ab_cdefu64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let bytes = DLT.as_bytes();
    for _ in 0..400 {
        // Delete or repeat a stretch of the definition.
        let at = (next() % bytes.len() as u64) as usize;
        let n = (next() % 40) as usize;
        let mut text = bytes[..at].to_vec();
        if next() % 2 == 0 {
            text.extend_from_slice(&bytes[(at + n).min(bytes.len())..]);
        } else {
            text.extend_from_slice(&bytes[at..(at + n).min(bytes.len())]);
            text.extend_from_slice(&bytes[at..]);
        }
        let Ok(text) = String::from_utf8(text) else { continue };
        let Ok(p) = KsyProtocol::parse(&text) else { continue };
        for _ in 0..20 {
            let msg: Vec<u8> = (0..next() % 40).map(|_| next() as u8).collect();
            let mut found = Vec::new();
            p.split(&msg, &mut found);
            let mut out = Vec::new();
            p.render(&msg, &AT, &mut out);
            for id in 0..p.schema().len() {
                p.field(&msg, &AT, id);
            }
            p.level(&msg, &AT);
            p.detail(&msg, &AT);
        }
    }
}

/// A message whose body has a size of its own (a 4-byte length) and an
/// optional field that is there when that body is long enough.
const SIZED_BODY: &str = "meta:\n  id: t\n  endian: be\nseq:\n  - { id: len, type: u4 }\n  - { id: body, type: body, size: len }\ntypes:\n  body:\n    seq:\n      - { id: inner, type: inner }\n      - { id: rest, size-eos: true }\n    -nerka-text: \"[{inner}][ rest {rest}]\"\n  inner:\n    seq:\n      - { id: a, type: u1 }\n      - { id: r, size: 1 }\n      - { id: b, size: 2, if: _io.size > 2 }\n      - { id: c, type: u1, if: _io.size > 4 }\n    -nerka-text: \"a {a}[ b {b}][ c {c}]\"\n-nerka:\n  name: T\n  framing: { length: 4 + len }\n  fields:\n    b: body.inner.b\n    c: body.inner.c\n    x: body\n  columns: [x]\n";

#[test]
fn an_optional_field_on_the_bodys_size_is_decided_per_message() {
    // Read inside the body (its text), `_io.size` is the body's: it was
    // taken as a constant, and the first message decided for all others.
    let p = load(SIZED_BODY);
    // Each message is followed by more of the stream, as in a capture.
    let long = [0, 0, 0, 4, 5, 6, 7, 8, 0xee, 0xee, 0xee];
    let short = [0, 0, 0, 2, 7, 9, 0xee, 0xee, 0xee, 0xee, 0xee];
    for _ in 0..2 {
        assert_eq!(render(&p, &long), "a 5 b 07 08");
        assert_eq!(field(&p, &long, "b").as_deref(), Some("\u{7}\u{8}"));
        assert_eq!(render(&p, &short), "a 7");
        assert_eq!(field(&p, &short, "b"), None);
        assert_eq!(field(&p, &short, "c"), None);
    }
    // The other way round, in a fresh definition.
    let p = load(SIZED_BODY);
    assert_eq!(render(&p, &short), "a 7");
    assert_eq!(render(&p, &long), "a 5 b 07 08");
    assert_eq!(field(&p, &long, "b").as_deref(), Some("\u{7}\u{8}"));
}

#[test]
fn a_field_past_its_messages_end_has_no_value() {
    // The UDS of a diagnostic message that has none: the bytes after the
    // message (the next record) are not its service.
    let text = "meta:\n  id: t\n  endian: be\nseq:\n  - { id: len, type: u4 }\n  - { id: body, type: body, size: len }\ntypes:\n  body:\n    seq:\n      - { id: sa, type: u2 }\n      - { id: ta, type: u2 }\n      - { id: uds, type: uds, size-eos: true }\n  uds:\n    seq:\n      - { id: sid, type: u1 }\n      - { id: did, type: u2 }\n-nerka:\n  name: T\n  framing: { length: 4 + len }\n  fields:\n    ta: body.ta\n    sid: body.uds.sid\n    did: body.uds.did\n    x: body.sa\n  columns: [x]\n";
    let p = load(text);
    let whole = [0, 0, 0, 7, 0x0e, 0x80, 0x10, 0x01, 0x22, 0xf1, 0x90, 0xee];
    assert_eq!(field(&p, &whole, "sid").as_deref(), Some("34"));
    assert_eq!(field(&p, &whole, "did").as_deref(), Some("61840"));
    let no_uds = [0, 0, 0, 4, 0x0e, 0x80, 0x10, 0x01, 0x22, 0xf1, 0x90, 0xee];
    assert_eq!(field(&p, &no_uds, "ta").as_deref(), Some("4097"));
    assert_eq!(field(&p, &no_uds, "sid"), None);
    assert_eq!(field(&p, &no_uds, "did"), None);
    let half = [0, 0, 0, 6, 0x0e, 0x80, 0x10, 0x01, 0x22, 0xf1, 0x90, 0xee];
    assert_eq!(field(&p, &half, "sid").as_deref(), Some("34"));
    assert_eq!(field(&p, &half, "did"), None, "one byte of two");
    let no_ta = [0, 0, 0, 3, 0x0e, 0x80, 0x10, 0x01, 0x22, 0xee];
    assert_eq!(field(&p, &no_ta, "ta"), None);
    assert_eq!(field(&p, &no_ta, "sid"), None);
}

#[test]
fn a_definition_names_its_datagrams() {
    let text = small("  - { id: x, type: u1 }", "    x: x")
        .replace("  framing: datagram", "  framing: datagram\n  match:\n    - 40000\n    - { port: 40001, src: 10.0.0.0/8 }\n    - port=40002-40009,vlan=3");
    let p = load(&text);
    let rules: Vec<String> = p.routes().iter().map(ToString::to_string).collect();
    assert_eq!(rules, ["40000", "port=40001,src=10.0.0.0/8", "port=40002-40009,vlan=3"]);
    let loaded = crate::input::proto::LoadedProtocol::new(std::sync::Arc::new(p));
    assert_eq!(loaded.routes.len(), 3);
    let bad = small("  - { id: x, type: u1 }", "    x: x")
        .replace("  framing: datagram", "  framing: datagram\n  match: [ { port: 1, vlan: 0 } ]");
    assert_eq!(error(&bad).2, "VLAN id 0 isn't 1 to 4094");
    // A transport named, an Ethernet frame by its EtherType.
    let text = small("  - { id: x, type: u1 }", "    x: x").replace(
        "  framing: datagram",
        "  framing: datagram\n  match: [ { udp: 13400 }, 13401, { eth: 0x88B5, vlan: 5 } ]",
    );
    let rules: Vec<String> = load(&text).routes().iter().map(ToString::to_string).collect();
    assert_eq!(rules, ["udp=13400", "13401", "eth=0x88b5,vlan=5"]);
    // TCP only for messages that say their length.
    let tcp = small("  - { id: x, type: u1 }", "    x: x")
        .replace("  framing: datagram", "  framing: datagram\n  match: [ tcp=13400 ]");
    let e = "T reads UDP, Ethernet: `tcp=13400` can't match (TCP needs messages that say their length)";
    assert_eq!(error(&tcp).2, e);
    let framed = tcp.replace("framing: datagram", "framing: { length: 1 }");
    assert_eq!(load(&framed).routes()[0].to_string(), "tcp=13400");
    let bad = small("  - { id: x, type: u1 }", "    x: x")
        .replace("  framing: datagram", "  framing: datagram\n  match: [ { eth: 0x88B5, port: 1 } ]");
    assert_eq!(error(&bad).2, "an Ethernet rule (eth=) can't have a port: it isn't IP");
}

#[test]
fn booleans_meet_only_booleans() {
    // Flags from instances, as a definition reads bits out of bytes.
    let base = "meta:\n  id: t\n  endian: le\nseq:\n  - { id: ra, type: u1 }\n  - { id: rb, type: u1 }\ninstances:\n  fa: { value: ra & 0x10 != 0 }\n  fb: { value: rb & 0x10 != 0 }\n  ok: { value: fa & fb }\n-nerka:\n  name: T\n  framing: datagram\n  fields:\n    x: ok\n  columns: [x]\n";
    let p = load(base);
    // `&` of two booleans is a boolean, through an instance too.
    assert_eq!(render(&p, &[0x10, 0x10]), "true");
    assert_eq!(render(&p, &[0x10, 0]), "false");
    let p = load(&base.replace("    x: ok", "    x: { from: ok, map: { true: yes, false: no } }"));
    assert_eq!(render(&p, &[0x10, 0x10]), "yes");
    assert_eq!(render(&p, &[0, 0]), "no");
    for (expr, on, off) in [("fa and not fb", "1", "0"), ("fa == true", "1", "0"), ("fa != false", "1", "0")] {
        let p = load(&base.replace("    x: ok", &format!("    x: {expr}")));
        assert_eq!(
            (field(&p, &[0x10, 0], "x").as_deref(), field(&p, &[0, 0], "x").as_deref()),
            (Some(on), Some(off)),
            "{expr}"
        );
    }
    // `flag != 0` was always true and `flag == 0` never: an error now.
    let never = "compares a boolean with a number, which is never equal; use the boolean as it is (`flag`, `not flag`) or compare it with `true` / `false`";
    assert_eq!(error(&base.replace("    x: ok", "    x: fa != 0")), (15, 8, format!("`!=` {never}")));
    assert_eq!(error(&base.replace("    x: ok", "    x: 1 == fb")), (15, 8, format!("`==` {never}")));
    assert_eq!(
        error(&base.replace("value: fa & fb", "value: fa & 1")),
        (
            10,
            16,
            "`&` mixes a boolean with a number; use `and` / `or` on booleans, or make the number one (`x != 0`)".into()
        )
    );
    assert_eq!(error(&base.replace("    x: ok", "    x: fa + 1")).2, "`+` takes numbers, not a boolean");
    assert_eq!(
        error(&base.replace("    x: ok", "    x: \"fa == 'x'\"")).2,
        format!("`==` {}", never.replace("a number", "bytes"))
    );
    assert_eq!(
        error(&base.replace("    x: ok", "    x: { from: ok, map: { 1: yes } }")),
        (15, 27, "this value is a boolean: its `map` keys are `true` and `false`".into())
    );
    assert_eq!(
        error(&base.replace("    x: ok", "    x: { from: ra, map: { true: yes } }")).2,
        "this value is a number: a `map` key isn't `true` / `false`"
    );
    // Numbers keep their truth in `and` / `or` / `not`.
    let p = load(&base.replace("    x: ok", "    x: ra and not rb"));
    assert_eq!(field(&p, &[3, 0], "x").as_deref(), Some("1"));

    // A `b1`: its `valid` and the cases switching on it.
    let bits = "meta:\n  id: t\n  endian: le\nseq:\n  - { id: f, type: b1 }\n  - { id: g, type: b1, enum: onoff }\n  - { id: body, type: { switch-on: f, cases: { true: u1, false: u2 } } }\nenums:\n  onoff: { 0: off, 1: on }\n-nerka:\n  name: T\n  framing: datagram\n  fields:\n    x: \"g == onoff::on and f\"\n  columns: [x]\n";
    let p = load(bits);
    assert_eq!(field(&p, &[0b1100_0000, 7], "x").as_deref(), Some("1"));
    assert_eq!(
        error(&bits.replace("{ id: f, type: b1 }", "{ id: f, type: b1, valid: 1 }")),
        (5, 31, "a `b1` is a boolean: its `valid` is `true` or `false`".into())
    );
    let _ = load(&bits.replace("{ id: f, type: b1 }", "{ id: f, type: b1, valid: true }"));
    assert_eq!(
        error(&bits.replace("{ true: u1, false: u2 }", "{ 1: u1, 0: u2 }")).2,
        "this switches on a boolean: its cases are `true` and `false`"
    );
}
