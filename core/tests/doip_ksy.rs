//! examples/protocols/doip.ksy on a made-up diagnostic session
//! (core/examples/gen_doip.rs): DoIP over UDP and TCP, and the UDS inside.

#[path = "../examples/gen_doip.rs"]
#[allow(dead_code)]
mod gen_doip;

use nerka_core::input::capture::{self, CaptureOptions};
use nerka_core::input::proto::ksy::KsyProtocol;
use nerka_core::input::proto::{LoadedProtocol, Records};
use nerka_core::{Filter, LogSource, Progress, Query, search};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../examples/protocols/doip.ksy");

fn session() -> Records {
    let ksy = KsyProtocol::parse(DEFINITION).expect("doip.ksy");
    let options = CaptureOptions { protocols: vec![LoadedProtocol::new(Arc::new(ksy))], ..Default::default() };
    let (source, stats) = capture::from_bytes("doip.pcap", gen_doip::capture(), &options).expect("capture");
    assert_eq!((stats.msg_skipped, stats.stream_gaps), (0, 0), "{:?}", stats.notes());
    source
}

fn lines(source: &dyn LogSource, query: &str) -> Vec<u64> {
    let q = Query::compile_for(query, source.schema()).unwrap_or_else(|e| panic!("{query}: {e:?}"));
    search(source, &Filter::Query(q), &Progress::new()).expect("search").lines
}

fn payload(source: &dyn LogSource, line: u64) -> String {
    let text = source.line_text(line).unwrap().into_owned();
    text.rsplit('\t').next().unwrap().to_owned()
}

#[test]
fn every_message_of_the_session_is_read() {
    let s = session();
    assert_eq!(s.line_count(), 44);
    assert_eq!(lines(&s, "ptype == announcement").len(), 3);
    assert_eq!(lines(&s, "net.transport == UDP"), lines(&s, "ptype == announcement OR ptype == vehicle_id_req"));
    // The identification answer, from port 13400 to the tester's: read as
    // a reply of the rule `13400`.
    assert_eq!(lines(&s, "ptype == vehicle_id_req"), [42]);
    assert_eq!(lines(&s, "ptype == announcement AND net.sport == 13400 AND net.port == 52000"), [43]);
    assert_eq!(lines(&s, "ptype == diag").len(), 27);
    assert_eq!(lines(&s, "ptype == diag_ack").len(), 10);
    assert_eq!(lines(&s, "net.stream == 1").len(), 2, "the second connection");
    // The answer cut over two segments, and two requests in one segment.
    assert_eq!(payload(&s, 22), "ReadDataByIdentifier+ sparePartNumber 0xf187 50 4e 2d 30 30 30 31 f1 89 01 02 03");
    assert_eq!((payload(&s, 36), payload(&s, 37)), ("ReadDTCInformation 0x2 ff".into(), "ECUReset 0x1".into()));
}

#[test]
fn uds_fields_and_text() {
    let s = session();
    assert_eq!(payload(&s, 6), "DiagnosticSessionControl+ extended P2 50 ms P2* 5000 ms");
    // A named DID shows its number too, so a search for `f190` finds it.
    assert_eq!(payload(&s, 19), "ReadDataByIdentifier+ vin 0xf190 \"TSTVIN00000000042\"");
    assert_eq!(payload(&s, 12), "SecurityAccess- invalidKey 0x35");
    // The text is `payload`, as every protocol's: one query for all of them.
    assert_eq!(lines(&s, "payload ~ /invalidKey/"), [12]);
    assert_eq!(payload(&s, 41), "unknown_target 0x3 22 f1 90");
    assert_eq!(lines(&s, "service == SecurityAccess").len(), 6, "requests and their answers");
    assert_eq!(lines(&s, "service == SecurityAccess AND resp == negative"), [12]);
    assert_eq!(lines(&s, "nrc == requestCorrectlyReceivedResponsePending").len(), 4);
    assert_eq!(
        lines(&s, "did == 0xf190"),
        [16, 19, 31, 40],
        "asked, answered (the pending answer has none), written, asked of B"
    );
    assert_eq!(lines(&s, "session == extended"), [4, 6]);
    assert_eq!(lines(&s, "p2 == 50 AND p2star == 5000"), [6]);
    assert_eq!(lines(&s, "spr == 1"), [29]);
    assert_eq!(lines(&s, "rid == 0xff00").len(), 2);
    assert_eq!(lines(&s, "sa == 0x0e80 AND ta == 0x1001 AND resp == request").len(), 12);
    assert_eq!(lines(&s, "vin == TSTVIN00000000042").len(), 3, "two announcements and the identification answer");
    assert_eq!(lines(&s, "code == success"), [3]);
    // `uds`: the UDS message's bytes as hex, for any byte pattern.
    assert_eq!(lines(&s, "uds ~ /^2e f1 90/"), [31], "the write");
    assert_eq!(lines(&s, "uds ~ /f1 90/"), lines(&s, "did == 0xf190"));
    assert_eq!(lines(&s, "uds ~ /^62 f1 90 54 53 54/"), [19]);
}

/// A request and its answers: the time to each answer, the pending ones
/// before the last, what the last said, and the line of the other.
#[test]
fn requests_and_answers_are_paired() {
    let s = session();
    let f = |line: u64, name: &str| {
        let id = s.schema().iter().position(|d| d.name == name).unwrap();
        s.field(line, id).map(|v| match v {
            nerka_core::FieldValue::F64(x) => format!("{x}"),
            nerka_core::FieldValue::U64(x) => format!("{x}"),
            nerka_core::FieldValue::Str(b) => String::from_utf8_lossy(&b).into_owned(),
        })
    };
    let sv = |v: &str| Some(v.to_owned());
    // Session control: answered after 13 ms.
    assert_eq!((f(4, "answered"), f(4, "pair"), s.paired(4)), (sv("positive"), sv("7"), Some(6)));
    assert_eq!((f(6, "rt"), f(6, "pending"), f(6, "pair"), s.paired(6)), (sv("13"), sv("0"), sv("5"), Some(4)));
    // The routine: three pending answers, a second apart, then the last.
    assert_eq!(lines(&s, "pair == 24"), [25, 26, 27, 28], "line 24 (from 1) is the request");
    assert_eq!((f(27, "rt"), f(27, "pending")), (sv("3001"), None));
    assert_eq!((f(28, "rt"), f(28, "pending")), (sv("3701"), sv("3")));
    assert_eq!(f(23, "answered"), sv("positive"));
    // Refused; never answered (and the request to an unknown address);
    // a suppressed answer isn't waited for.
    assert_eq!(lines(&s, "answered == negative"), [10, 31]);
    assert_eq!(lines(&s, "answered == none"), [34, 40]);
    assert_eq!((f(29, "answered"), s.paired(29)), (None, None));
    // Two requests in one segment, each answered.
    assert_eq!((s.paired(36), s.paired(37)), (Some(38), Some(39)));
    assert_eq!(lines(&s, "rt > 100"), [19, 25, 26, 27, 28]);
    assert_eq!(lines(&s, "pending > 0"), [19, 28]);
}

/// Sorted by time with another file, the pairs keep: the rows move, and
/// `pair` is the other's line in its own file.
#[test]
fn pairs_hold_in_a_merged_view() {
    use nerka_core::input::concat::Concat;
    use nerka_core::input::merged::Merged;
    let parts: Vec<Box<dyn LogSource>> = vec![Box::new(session()), Box::new(session())];
    let merged = Merged::new(Concat::new(parts).expect("concat"), &Progress::new()).expect("merged");
    let pair = merged.schema().iter().position(|d| d.name == "pair").unwrap();
    let mut n = 0;
    for row in 0..merged.line_count() {
        if let Some(p) = merged.paired(row) {
            n += 1;
            assert!(merged.paired(p).is_some(), "row {row}: the other way too");
            let Some(nerka_core::FieldValue::U64(at)) = merged.field(row, pair) else { panic!("row {row}: no pair") };
            assert_eq!(merged.line_in_file(p) + 1, at, "row {row}");
            assert_eq!(
                merged.line_text(row).unwrap().split('\t').nth(2),
                merged.line_text(p).unwrap().split('\t').nth(3),
                "addresses swap"
            );
        }
    }
    assert_eq!(n, 2 * 24);
}

/// examples/packs/uds.nerka-pack's queries on the session: each finds
/// what its note says (a field renamed in doip.ksy fails here).
#[test]
fn the_uds_pack_finds_its_lines() {
    use nerka_core::pack::{ParamValue, Params};
    let s = session();
    let pack = nerka_core::pack::parse_pack("uds", include_str!("../../examples/packs/uds.nerka-pack")).expect("pack");
    let nfd = |id: &str, params: &[(&str, &str)]| {
        let params: Params = params.iter().map(|(k, v)| (k.to_string(), ParamValue::literal(*v))).collect();
        let q = pack.query(id).unwrap_or_else(|| panic!("{id}"));
        let own = nerka_core::pack::fill_params(&q.text, &params).expect("params");
        match &q.parent {
            Some(p) => format!("({}) AND ({own})", pack.query(p).expect("parent").text),
            None => own,
        }
    };
    let found = |id: &str, params: &[(&str, &str)]| lines(&s, &nfd(id, params));
    assert_eq!(found("negative", &[]), [12, 33]);
    assert_eq!(found("pending", &[]), [18, 25, 26, 27]);
    assert_eq!(found("security_denied", &[]), [12]);
    assert_eq!(found("unanswered", &[]), [34, 40]);
    assert_eq!(found("slow", &[("ms", "100")]), [19, 25, 26, 27, 28]);
    assert_eq!(found("session", &[]), [6]);
    assert_eq!(found("doip_refused", &[]), [41]);
    assert_eq!(
        found("ecu", &[("address", "0x1001")]).len(),
        39,
        "all but B's, the routing request (no target) and the identification request"
    );
    assert_eq!(pack.queries.len(), 8, "a query added here gets a line above");
}

#[test]
fn levels() {
    let s = session();
    // Negative answers (not pending) and the NACK.
    assert_eq!(lines(&s, "level >= ERROR"), [12, 33, 41]);
    assert_eq!(lines(&s, "level == DEBUG AND resp == negative").len(), 4, "pending");
    assert_eq!(lines(&s, "level == DEBUG AND resp == request").len(), 13);
    assert_eq!(lines(&s, "level == INFO AND resp == positive").len(), 8);
}
