use super::*;

const VISION: &str = "\
# Camera team's queries.
pack vision   # camera team

query cam_scope(ecu, cam)  labels: system/vision
    ecu == $ecu AND ctid == $cam

query frame_drops(cam)  parent: cam_scope  labels: system/vision, perf  color: violet
    payload ~ /$cam frame drop/

query noise
    \"heartbeat\"
    OR /^\\s*$/
";

fn pack(text: &str) -> Pack {
    parse_pack("t.nerka-pack", text).unwrap_or_else(|e| panic!("{e}"))
}

/// Owner, 2026-11-15: a `signals:` entry for a group the query no longer
/// captures (a typo, a group renamed) was ignored silently; now it is
/// found, counting the parents' groups and groups named with parameters.
#[test]
fn stale_signals_entries_are_found() {
    assert_eq!(
        captured_groups(r"/a(?<x>\d)(?P<y>\d)(?<=z)(?<!w)(?<drops_$cam>\d)/ AND /(?<x>.)/"),
        ["x", "y", "drops_$cam"]
    );
    let text = "pack p
query base
    /ecu=(?<ecu>\\w+)/
query speed  parent: base  signals: speed:num, ecu:enum, sped:num, moving:value(1)
    /speed=(?<speed>\\d+)/
";
    let mut lib = Library::new();
    lib.add(parse_pack("p.nerka-pack", text).unwrap()).unwrap();
    let (_, q) = lib.get("p.speed").unwrap();
    assert_eq!(lib.stale_signals("p", q), ["sped"], "the parent's ecu counts; moving has a value");
    assert_eq!(lib.all_stale_signals(), [("p.speed".to_owned(), "sped".to_owned())]);
}

/// Owner, 2026-11-15: a `signals:` line takes the query's parameters, an
/// entry filled in per instance; an option may use only the parameters its
/// name does (instances with one name share its options).
#[test]
fn signals_entries_take_parameters() {
    let text = "pack cam
query drops(cam, ecu)  signals: drops_${cam}:num:per(ecu_${cam}):default(0), total:num
    /$cam drop (?<drops_$cam>\\d+) total (?<total>\\d+) $ecu/
";
    let p = parse_pack("cam.nerka-pack", text).unwrap();
    let q = p.query("drops").unwrap();
    assert_eq!(q.signals[0].0, "drops_${cam}");
    assert_eq!(q.signals[0].1.spec(), "num:per(ecu_${cam}):default(0)");
    // Written back as it was.
    let again = parse_pack("cam.nerka-pack", &format!("pack cam\n{}", format_query(q))).unwrap();
    assert_eq!(again.query("drops").unwrap().signals, q.signals);
    // Filled in for an instance.
    let params: Params = [("cam".to_owned(), ParamValue::literal("CAM1"))].into();
    let (name, o) = fill_signal(&q.signals[0].0, &q.signals[0].1, &params).unwrap();
    assert_eq!((name.as_str(), o.spec().as_str()), ("drops_CAM1", "num:per(ecu_CAM1):default(0)"));
    assert!(fill_signal("drops_$cam", &q.signals[0].1, &Params::new()).is_none(), "no value");
    let dash: Params = [("cam".to_owned(), ParamValue::literal("CAM-1"))].into();
    assert!(fill_signal("drops_$cam", &q.signals[0].1, &dash).is_none(), "not a name");
    // Captured groups count with parameters: nothing is stale.
    let mut lib = Library::new();
    lib.add(p).unwrap();
    assert!(lib.all_stale_signals().is_empty());

    let err = |line: &str| parse_pack("t.nerka-pack", &format!("pack t\n{line}\n    /x/\n")).unwrap_err().to_string();
    assert!(
        err("query a(cam)  signals: d_$x:num").contains("'$x' is not declared"),
        "{}",
        err("query a(cam)  signals: d_$x:num")
    );
    let e = err("query a(ecu)  signals: drops:num:per(ecu_$ecu)");
    assert!(
        e.contains("an option uses '$ecu' but the name 'drops' doesn't") && e.starts_with("t.nerka-pack:2:"),
        "{e}"
    );
}

#[test]
fn signals_attribute_pins_kinds() {
    use crate::signal::{SignalKind, SignalOptions};
    let p = pack("pack p\nquery q  signals: v:num, t:time, v:enum\n    /v=(?<v>\\d+)/\n");
    let kind = |k| SignalOptions { kind: Some(k), ..Default::default() };
    assert_eq!(
        p.queries[0].signals,
        [("t".to_owned(), kind(SignalKind::Time)), ("v".to_owned(), kind(SignalKind::Enum))]
    );
    assert!(format_query(&p.queries[0]).starts_with("query q  signals: t:time, v:enum\n"));
    let e = parse_pack("t", "pack p\nquery q  signals: v:big\n    /x/\n").unwrap_err();
    assert!(e.to_string().contains("invalid signal 'v:big'"), "{e}");
    // Owner, 2026-11-14: a saved signal's options, written back the same.
    let text = "pack p\nquery q  signals: s:enum:per(ecu1):default(not ready), t:time\n    /s=(?<s>\\w+)/\n";
    let q = &pack(text).queries[0];
    assert_eq!(q.signals[0].1, SignalOptions::parse("enum:per(ecu1):default(not ready)").unwrap());
    assert!(format_query(q).starts_with("query q  signals: s:enum:per(ecu1):default(not ready), t:time\n"));
    let e = parse_pack("t", "pack p\nquery q  signals: s:per(9)\n    /x/\n").unwrap_err();
    assert!(e.to_string().contains("not a lifecycle's name"), "{e}");
    // An advanced value, spaces and all, written back the same; a wrong one
    // said when the pack is read.
    let text = "pack p\nquery q  signals: s:default(0):value(@s + ($v == up)), t:time\n    /v=(?<v>\\w+)/\n";
    let q = &pack(text).queries[0];
    assert_eq!(q.signals[0].1.value.as_deref(), Some("@s + ($v == up)"));
    assert!(format_query(q).starts_with("query q  signals: s:default(0):value(@s + ($v == up)), t:time\n"));
    // A `,` inside a value doesn't end the signal.
    let text = "pack p\nquery q  signals: s:enum:value(if($v == up, on, off)), t:time\n    /v=(?<v>\\w+)/\n";
    let q = &pack(text).queries[0];
    assert_eq!(
        q.signals.iter().map(|(n, o)| (n.as_str(), o.value.as_deref())).collect::<Vec<_>>(),
        [("s", Some("if($v == up, on, off)")), ("t", None)]
    );
    assert!(format_query(q).starts_with("query q  signals: s:enum:value(if($v == up, on, off)), t:time\n"));
    let e = parse_pack("t", "pack p\nquery q  signals: s:value($s = 1)\n    /x/\n").unwrap_err();
    assert!(e.to_string().contains("write == to compare"), "{e}");
}

#[test]
fn parses_the_example() {
    let p = pack(VISION);
    assert_eq!(p.name, "vision");
    let ids: Vec<&str> = p.queries.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, ["cam_scope", "frame_drops", "noise"]);
    let fd = &p.queries[1];
    assert_eq!(fd.parent.as_deref(), Some("cam_scope"));
    assert_eq!(fd.labels, ["system/vision", "perf"]);
    assert_eq!(fd.params, ["cam"]);
    assert_eq!(fd.color.as_deref(), Some("violet"));
    assert_eq!(fd.text, "payload ~ /$cam frame drop/");
    assert_eq!(fd.line, 6);
    assert_eq!(p.queries[0].params, ["ecu", "cam"]);
    // Multi-line bodies keep their lines; `$` before `/` is the anchor.
    assert_eq!(p.queries[2].text, "\"heartbeat\"\nOR /^\\s*$/");
    assert!(p.queries[2].params.is_empty() && p.queries[2].labels.is_empty());
    assert_eq!(p.parent_of(fd).as_deref(), Some("vision.cam_scope"));
}

#[test]
fn details() {
    let p = pack(
        "pack p\n\
         query a(v)  color: #FF8000  labels: x,x , y/z-1\n\
         \x20   /a$$b\\$c #x/\n\
         \n\
         \x20     AND \"${v}\"\n\
         \n\
         query b(v)   parent: other.a\n\
         \tapid == ${v}\n",
    );
    let a = &p.queries[0];
    assert_eq!(a.color.as_deref(), Some("#FF8000"));
    assert_eq!(a.labels, ["x", "y/z-1"]);
    // Blank lines inside a body are kept, trailing ones dropped, the
    // common indent removed. `$$` and `\$` aren't parameters, and `#`
    // isn't a comment inside a body.
    assert_eq!(a.text, "/a$$b\\$c #x/\n\n  AND \"${v}\"");
    assert_eq!(p.parent_of(&p.queries[1]).as_deref(), Some("other.a"));
}

/// `(line, column)` 1-based as shown to users, and the message.
fn error(text: &str) -> (usize, usize, String) {
    let e = parse_pack("t", text).unwrap_err();
    assert!(e.to_string().starts_with("t:"), "{e}");
    let (l, c) = e.pos.unwrap_or_else(|| panic!("no position: {e}"));
    (l + 1, c + 1, e.msg)
}

#[track_caller]
fn assert_error(text: &str, line: usize, col: usize, msg: &str) {
    let (l, c, m) = error(text);
    assert!(m.contains(msg), "message {m:?} doesn't contain {msg:?}");
    assert_eq!((l, c), (line, col), "position of {m:?}");
}

#[test]
fn file_level_errors() {
    assert_error("  x\npack p\n", 1, 3, "indented text outside a query");
    assert_error("pack\n", 1, 5, "expected a pack name");
    assert_error("pack a b\n", 1, 8, "is quoted: pack \"my pack\"");
    assert_error("pack a.b\n", 1, 6, "invalid pack name 'a.b'");
    assert_error("pack \"a b\n", 1, 6, "missing closing '\"'");
    assert_error("pack \"a.b\"\n", 1, 7, "invalid pack name 'a.b'");
    assert_error("pack \" a\"\n", 1, 7, "invalid pack name ' a'");
    assert_error("pack \"a b\" c\n", 1, 12, "unexpected text after the pack name");
    assert_error("pack a\npack b\n", 2, 1, "second 'pack' line");
    assert_error("query a\n  /x/\n", 1, 1, "expected 'pack NAME'");
    assert_error("pack p\nqueries a\n", 2, 1, "expected 'query' but found 'queries'");
    assert_error("pack p\nquery a\n  /x/\nquery a\n  /y/\n", 4, 7, "already defined on line 2");
    let e = parse_pack("t", "# only a comment\n").unwrap_err();
    assert_eq!((e.pos, e.msg.as_str()), (None, "no 'pack NAME' line"));
    assert_eq!(e.to_string(), "t: no 'pack NAME' line");
}

#[test]
fn quoted_pack_names() {
    let p = pack(
        "pack \"camera team\"   # a comment
query scope
  /x/
query drops  parent: scope
  /y/
",
    );
    assert_eq!(p.name, "camera team");
    assert_eq!(p.parent_of(&p.queries[1]).as_deref(), Some("camera team.scope"));
    let child = pack(
        "pack other
query c  parent: \"camera team.scope\"
  /z/
",
    );
    assert_eq!(child.queries[0].parent.as_deref(), Some("camera team.scope"));
    let mut lib = Library::new();
    lib.add(p).unwrap();
    lib.add(child).unwrap();
    assert_eq!(lib.chain("other.c"), ["camera team.scope", "other.c"]);
    let sel = Selection { include: vec![Pick::Query("camera team.drops".into())], ..Default::default() };
    assert_eq!(expand(&sel, &lib, &Params::new()).unwrap().nfd, "(/x/) AND (/y/)");
    // Written back quoted.
    let q = PackQuery { parent: Some("camera team.scope".into()), ..lib.get("other.c").unwrap().1.clone() };
    assert!(format_query(&q).starts_with("query c  parent: \"camera team.scope\""));
}

#[test]
fn header_errors() {
    let q = |h: &str| format!("pack p\n{h}\n  /x/\n");
    assert_error(&q("query"), 2, 6, "expected a query name");
    assert_error(&q("query a-b"), 2, 7, "invalid query name 'a-b'");
    assert_error(&q("query \"a b"), 2, 7, "missing closing '\"'");
    assert_error(&q("query \"a.b\""), 2, 8, "invalid query name 'a.b'");
    assert_error(&q("query \" a\""), 2, 8, "invalid query name ' a'");
    assert_error(&q("query \"\""), 2, 8, "invalid query name ''");
    assert_error(&q("query a  parent: \"x.y.z\""), 2, 18, "invalid parent");
    assert_error(&q("query \"a b\"  parent: \"a b\""), 2, 22, "its own parent");
    let p = pack(&q("query \"xyz logs\"(cam)  parent: \"other.cam scope\"  labels: x"));
    assert_eq!(p.queries[0].id, "xyz logs");
    assert_eq!(p.queries[0].params, ["cam"]);
    assert_eq!(p.queries[0].parent.as_deref(), Some("other.cam scope"));
    assert_error(&q("query a(x, y"), 2, 8, "missing ')'");
    assert_error(&q("query a(x, 1y)"), 2, 12, "invalid parameter name '1y'");
    assert_error(&q("query a(x,)"), 2, 11, "invalid parameter name ''");
    assert_error(&q("query a(x, x)"), 2, 12, "declared twice");
    assert_error(&q("query a  labels: x  labels: y"), 2, 21, "'labels:' is given twice");
    assert_error(&q("query a  color:"), 2, 10, "'color:' needs a value");
    assert_error(&q("query a  parent: a.b.c"), 2, 18, "invalid parent 'a.b.c'");
    assert_error(&q("query a  parent: a"), 2, 18, "its own parent");
    assert_error(&q("query a  labels: x, y z"), 2, 21, "separated by commas: 'y z'");
    assert_error(&q("query a  labels: x, a//b"), 2, 21, "invalid label 'a//b'");
    assert_error(&q("query a  color: Violet"), 2, 17, "invalid colour 'Violet'");
    assert_error(&q("query a  color: #12345"), 2, 17, "invalid colour '#12345'");
    assert_error(&q("query a  colour: red"), 2, 10, "unknown attribute 'colour:'");
    assert_error(&q("query a(x)  red"), 2, 13, "expected parent:, labels:, color: or signals: but found 'red'");
    // Attribute values may follow the colon directly.
    let p = pack(&q("query a  labels:x,y  parent:b  color:red  # comment"));
    assert_eq!(p.queries[0].labels, ["x", "y"]);
    assert_eq!(p.queries[0].parent.as_deref(), Some("b"));
    assert_eq!(p.queries[0].color.as_deref(), Some("red"));
}

#[test]
fn body_errors() {
    assert_error("pack p\nquery a\nquery b\n  /x/\n", 2, 1, "query 'a' has no text");
    assert_error("pack p\nquery a\n\n", 2, 1, "query 'a' has no text");
    assert_error("pack p\nquery a(x)\n  /${x-y}/\n", 3, 4, "invalid parameter name 'x-y'");
    assert_error("pack p\nquery a(x)\n  ecu == X\n  AND /$cam/\n", 4, 8, "parameter '$cam' is not declared");
    assert_error("pack p\nquery a(x)\n  \"${x\"\n", 3, 4, "missing '}'");
    // NFD syntax errors point into the file, across lines and indents.
    assert_error("pack p\nquery a\n    level >= ERROR\n    AND level >= LOUD\n", 4, 18, "unknown level 'LOUD'");
    assert_error("pack p\nquery a(cam)\n    ctid == $cam AND\n", 3, 21, "expected a condition");
    assert_error("pack p\nquery a(c)\n  /${c}(/\n", 3, 3, "invalid regex");
    // A parameter that is a bare value is fine; one that is a field name isn't.
    pack("pack p\nquery a(v)\n  apid == $v\n");
    assert_error("pack p\nquery a(f)\n  $f == x\n", 3, 6, "unexpected");
}

#[test]
fn library_loads_files_and_dirs() {
    let dir = std::env::temp_dir().join(format!("nerka-packs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.nerka-pack"), "pack ota\nquery swup  parent: vision.cam_scope  labels: ota\n  /x/\n")
        .unwrap();
    std::fs::write(dir.join("a.nerka-pack"), VISION).unwrap();
    std::fs::write(dir.join("ignored.txt"), "not a pack").unwrap();
    let mut lib = Library::new();
    lib.load(&dir).unwrap();
    let names: Vec<&str> = lib.packs().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["vision", "ota"]);
    assert_eq!(lib.get("ota.swup").unwrap().1.id, "swup");
    assert!(lib.get("ota.nope").is_none() && lib.get("swup").is_none());
    assert_eq!(lib.with_label("system"), ["vision.cam_scope", "vision.frame_drops"]);
    assert_eq!(lib.with_label("system/vision/"), ["vision.cam_scope", "vision.frame_drops"]);
    assert!(lib.with_label("sys").is_empty());
    assert_eq!(lib.labels(), ["ota", "perf", "system/vision"]);

    let e = lib.load(&dir.join("a.nerka-pack")).unwrap_err();
    assert!(e.msg.contains("pack 'vision' is already loaded"), "{e}");
    std::fs::write(dir.join("c.nerka-pack"), "pack bad\nquery x\n  level >= LOUD\n").unwrap();
    let e = Library::new().load(&dir).unwrap_err();
    assert!(
        e.to_string().ends_with(
            "c.nerka-pack:3:12: unknown level 'LOUD' (TRACE or VERBOSE, DEBUG, INFO, NOTICE, WARN, ERROR, FATAL)"
        ),
        "{e}"
    );
    assert!(Library::new().load(&dir.join("missing.nerka-pack")).unwrap_err().pos.is_none());
    // Lenient loading keeps the good packs and lists the bad ones.
    let mut lenient = Library::new();
    let errs = lenient.load_lenient(&dir);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].file.ends_with("c.nerka-pack"));
    assert_eq!(lenient.packs().len(), 2);

    // Saving a query writes its pack file and reloads the pack.
    let mut q = lenient.get("ota.swup").unwrap().1.clone();
    q.text = "apid == SWUP2".into();
    lenient.save_query("ota", &q).unwrap();
    assert_eq!(lenient.get("ota.swup").unwrap().1.text, "apid == SWUP2");
    assert!(std::fs::read_to_string(dir.join("b.nerka-pack")).unwrap().contains(
        "    apid == SWUP2
"
    ));
    q.text = "level >= LOUD".into();
    assert!(lenient.save_query("ota", &q).is_err());
    assert!(lenient.save_query("nope", &q).is_err());
    assert_eq!(lenient.get("ota.swup").unwrap().1.text, "apid == SWUP2");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn search_matches_every_word_in_name_labels_note_or_text() {
    let mut lib = Library::new();
    let text = "pack vision\n## Frames the camera dropped.\nquery frame_drops  labels: perf\n    /frame drop/\nquery boot\n    /starting/\n";
    lib.add(parse_pack("t", text).unwrap()).unwrap();
    assert_eq!(lib.search("CAMERA"), ["vision.frame_drops"]);
    assert_eq!(lib.search("perf drop"), ["vision.frame_drops"]);
    assert_eq!(lib.search("vision.boot"), ["vision.boot"]);
    assert_eq!(lib.search("start"), ["vision.boot"]);
    assert_eq!(lib.search("").len(), 2);
    assert!(lib.search("perf boot").is_empty());
}
