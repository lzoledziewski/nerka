//! End-to-end tests of the `nerka` binary: what a script or an agent sees
//! (stdout, stderr, exit status) on generated files. Review finding R12
//! (review 2026-11-07, R12). No dependency beyond std: the
//! binary is `CARGO_BIN_EXE_nerka`, the DLT file comes from core's writer.

use nerka_core::Level;
use nerka_core::input::dlt::writer::{Msg, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const LOG: &str = "\
2026-11-07 10:00:00 [INFO] boot ok
2026-11-07 10:00:01 [WARN] disk 91% żółw
2026-11-07 10:00:02 [ERROR] net down: timeout
2026-11-07 10:00:03 [INFO] retry
2026-11-07 10:00:04 [ERROR] net down: timeout
";

/// A fresh folder for one test.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nerka-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn log_file(d: &Path) -> PathBuf {
    let f = d.join("app.log");
    std::fs::write(&f, LOG).unwrap();
    f
}

/// Six DLT messages: NAV / COM, levels error to info, one second apart.
fn dlt_file(d: &Path) -> PathBuf {
    let mut buf = Vec::new();
    let rows = [
        (Level::Info, "NAV", "route ok"),
        (Level::Error, "NAV", "gps lost"),
        (Level::Warn, "COM", "retry 1"),
        (Level::Error, "COM", "link down"),
        (Level::Warn, "NAV", "gps weak"),
        (Level::Info, "COM", "link up"),
    ];
    for (i, (level, apid, text)) in rows.into_iter().enumerate() {
        let mut m = Msg::log(level, "ECU1", apid, "MAIN", vec![Value::Str(text.into()).into()]);
        m.secs += i as u32;
        m.mcnt = i as u8;
        m.encode(&mut buf);
    }
    let f = d.join("trace.dlt");
    std::fs::write(&f, buf).unwrap();
    f
}

fn nerka(args: &[&str]) -> Output {
    // Keep the user's config (packs, signals) out of it.
    let home = std::env::temp_dir().join(format!("nerka-cli-home-{}", std::process::id()));
    Command::new(env!("CARGO_BIN_EXE_nerka"))
        .args(args)
        .env("APPDATA", &home)
        .env("LOCALAPPDATA", &home)
        .env("XDG_CONFIG_HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .output()
        .expect("run nerka")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn filter_prints_numbered_lines_and_counts() {
    let d = dir("filter");
    let f = log_file(&d);
    let o = nerka(&["filter", "level >= ERROR", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        out(&o),
        "3:2026-11-07 10:00:02 [ERROR] net down: timeout\n5:2026-11-07 10:00:04 [ERROR] net down: timeout\n"
    );
    let o = nerka(&["filter", "-c", "level >= WARN AND raw ~ /disk|timeout/", s(&f)]);
    assert_eq!(out(&o), "3\n");
    let o = nerka(&["filter", "-N", "raw ~ /żółw/", s(&f)]);
    assert_eq!(out(&o), "2026-11-07 10:00:01 [WARN] disk 91% żółw\n", "non-ASCII text comes out as it is");
}

/// `--before` / `--after`: the lines around each match by time, the
/// matches marked `>`, `--` between windows apart; a bad duration says so.
#[test]
fn filter_lines_around_a_match_by_time() {
    let d = dir("around");
    let f = log_file(&d);
    let o = nerka(&["filter", "--before", "1s", "raw ~ /retry/", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), " 3:2026-11-07 10:00:02 [ERROR] net down: timeout\n>4:2026-11-07 10:00:03 [INFO] retry\n");
    let o = nerka(&["filter", "--after", "0s", "level >= ERROR", s(&f)]);
    assert_eq!(
        out(&o),
        ">3:2026-11-07 10:00:02 [ERROR] net down: timeout\n--\n>5:2026-11-07 10:00:04 [ERROR] net down: timeout\n"
    );
    let o = nerka(&["filter", "-c", "--before", "2s", "--after", "1s", "raw ~ /retry/", s(&f)]);
    assert_eq!(out(&o), "4\n");
    let o = nerka(&["filter", "--before", "soon", "raw ~ /retry/", s(&f)]);
    assert!(!o.status.success());
    assert!(err(&o).contains("--before: 'soon' isn't a duration"), "{}", err(&o));
    // The same in a query, anywhere a query goes.
    let o = nerka(&["filter", "-c", "before(2s, /retry/) AND level >= ERROR", s(&f)]);
    assert_eq!(out(&o), "1\n");
}

#[test]
fn no_match_exits_1_with_no_output() {
    // grep's exit status (owner, 2026-11-24, docs/dev/ai.md): 1 when no line
    // is found, nothing said; `-c` still prints its 0.
    let d = dir("nomatch");
    let f = log_file(&d);
    let o = nerka(&["filter", "raw ~ /nothing here/", s(&f)]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("", ""));
    let o = nerka(&["search", "-c", "nothing here", s(&f)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(1), "0\n"));
    let o = nerka(&["filter", "--before", "1s", "raw ~ /nothing/", s(&f)]);
    assert_eq!(o.status.code(), Some(1));
    let o = nerka(&["filter", "level >= ERROR", s(&f)]);
    assert_eq!(o.status.code(), Some(0));
}

/// Each line of `o`'s stdout as JSON.
fn json_lines(o: &Output) -> Vec<nerka_core::json::Value> {
    out(o).lines().map(|l| nerka_core::json::parse(l).unwrap_or_else(|e| panic!("{e}: {l}"))).collect()
}

#[test]
fn json_for_scripts_and_agents() {
    // Workflow A of docs/dev/ai.md: structured output, bounded.
    use nerka_core::json::Value;
    // In UTC: a text log's times have no zone, and are read as local otherwise.
    let nerka = |a: &[&str]| nerka(&[&["--utc"][..], a].concat());
    let d = dir("json");
    let f = log_file(&d);
    let get = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    // A line: file, line from 1, time in UTC (RFC 3339), level, raw.
    let o = nerka(&["filter", "--json", "level >= ERROR", s(&f)]);
    let lines = json_lines(&o);
    assert_eq!(lines.len(), 2, "{}", out(&o));
    assert_eq!(get(&lines[0], "line"), Value::UInt(3));
    assert_eq!(get(&lines[0], "file"), Value::from(s(&f)));
    assert_eq!(get(&lines[0], "time"), Value::from("2026-11-07T10:00:02.000000Z"));
    assert_eq!(get(&lines[0], "level"), Value::from("ERROR"));
    assert_eq!(get(&lines[0], "raw"), Value::from("2026-11-07 10:00:02 [ERROR] net down: timeout"));
    // -m and --skip page; what's left is said: last in JSON, on stderr in text.
    let o = nerka(&["filter", "--json", "-m", "2", "--skip", "1", "level >= INFO", s(&f)]);
    let lines = json_lines(&o);
    let at: Vec<Value> = lines[..2].iter().map(|v| get(v, "line")).collect();
    assert_eq!(at, [Value::UInt(2), Value::UInt(3)]);
    assert_eq!(lines[2].to_string(), r#"{"more":2,"skip":3}"#);
    let o = nerka(&["search", "-m", "1", "net down", s(&f)]);
    assert_eq!(out(&o), "3:2026-11-07 10:00:02 [ERROR] net down: timeout\n");
    assert_eq!(err(&o), "nerka: 1 more line: --skip 1 for the next\n");
    // -c counts every match, whatever -m says.
    let o = nerka(&["filter", "--json", "-c", "-m", "1", "level >= INFO", s(&f)]);
    assert_eq!(out(&o), "{\"count\":5}\n");
    // Context by time: matches marked.
    let o = nerka(&["filter", "--json", "--before", "1s", "raw ~ /retry/", s(&f)]);
    let marks: Vec<Value> = json_lines(&o).iter().map(|v| get(v, "match")).collect();
    assert_eq!(marks, [Value::Bool(false), Value::Bool(true)]);
    // Typed fields of a DLT file; an unknown one is an error listing them.
    let dlt = dlt_file(&d);
    let o = nerka(&["filter", "--json", "--fields", "apid,mcnt", "apid == COM", s(&dlt)]);
    let lines = json_lines(&o);
    assert_eq!(lines.len(), 3, "{}", err(&o));
    assert_eq!(get(&lines[0], "fields").to_string(), r#"{"apid":"COM","mcnt":2}"#);
    let o = nerka(&["filter", "--json", "--fields", "nope", "apid == COM", s(&dlt)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("no field 'nope' (fields: "), "{}", err(&o));
    // open --json: what the file is.
    let o = nerka(&["open", "--json", s(&dlt)]);
    let v = &json_lines(&o)[0];
    assert_eq!(get(v, "lines"), Value::UInt(6));
    assert_eq!(get(&get(v, "levels"), "ERROR"), Value::UInt(2));
    assert!(get(v, "fields").as_array().unwrap().iter().any(|f| get(f, "name") == Value::from("apid")));
    assert!(get(&get(v, "time"), "first").as_str().unwrap().ends_with('Z'), "{v}");
    // lines and marks.
    let o = nerka(&["lines", "--json", s(&f), "4", "4"]);
    assert_eq!(get(&json_lines(&o)[0], "raw"), Value::from("2026-11-07 10:00:03 [INFO] retry"));
    std::fs::write(format!("{}.nerka-marks", s(&f)), "3\tthe first one\n").unwrap();
    let o = nerka(&["marks", "--json", s(&f)]);
    let m = &json_lines(&o)[0];
    assert_eq!((get(m, "line"), get(m, "note")), (Value::UInt(3), Value::from("the first one")), "{}", out(&o));
    // patterns and compare: one object each.
    let o = nerka(&["patterns", "--json", "--pattern-config", "-", "--values", s(&f)]);
    let v = &json_lines(&o)[0];
    assert_eq!(get(v, "total"), Value::UInt(5), "{v}");
    assert!(!get(v, "patterns").as_array().unwrap().is_empty());
    let o =
        nerka(&["compare", "--json", "--pattern-config", "-", "--a", "level == INFO", "--b", "level >= WARN", s(&f)]);
    let v = &json_lines(&o)[0];
    assert_eq!(get(&get(v, "b"), "lines"), Value::UInt(3), "{v}");
    assert!(get(v, "differences").as_array().is_some());
}

#[test]
fn compare_lists_the_same_too() {
    use nerka_core::json::Value;
    let get = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    let d = dir("compare-same");
    let (a, b) = (d.join("good.log"), d.join("bad.log"));
    let lines = |extra: &str| {
        let mut t: String = (0..40).map(|k| format!("tick {k}\nstate {}\n", ["on", "off"][k % 2])).collect();
        t += extra;
        t
    };
    std::fs::write(&a, lines("")).unwrap();
    std::fs::write(&b, lines("panic in task 7\n")).unwrap();
    // By default: only what changed.
    let o = nerka(&["compare", "--pattern-config", "-", s(&a), s(&b)]);
    assert!(out(&o).contains("New in B") && !out(&o).contains("Same in both"), "{}", out(&o));
    // The same ones, patterns only: what didn't change.
    let o = nerka(&["compare", "--pattern-config", "-", "--show", "same", "--rows", "patterns", s(&a), s(&b)]);
    let t = out(&o);
    assert!(t.contains("Same in both (score below 10.8)") && t.contains("tick <*>"), "{t}");
    assert!(!t.contains("New in B") && !t.contains("slot"), "{t}");
    let o = nerka(&["compare", "--json", "--pattern-config", "-", "--show", "all", "--rows", "values", s(&a), s(&b)]);
    let v = &json_lines(&o)[0];
    assert_eq!((get(v, "show"), get(v, "rows")), (Value::from("new,gone,changed,same"), Value::from("values")));
    let rows = get(v, "differences");
    let rows = rows.as_array().unwrap();
    assert!(!rows.is_empty() && rows.iter().all(|r| get(r, "change") == Value::from("same")), "{v}");
    assert!(rows.iter().all(|r| get(r, "value") != Value::Null && get(r, "ratio") != Value::Null), "{v}");
    // A wrong list says what it takes.
    let o = nerka(&["compare", "--show", "unchanged", s(&a), s(&b)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("new, gone, changed, same or all"), "{}", err(&o));
}

#[test]
fn an_agent_leaves_bookmarks() {
    use nerka_core::json::Value;
    let d = dir("agent-marks");
    let f = log_file(&d);
    let o = nerka(&["marks", "--add", "3", "--note", "the first error", s(&f)]);
    assert_eq!(out(&o), "B1 (ai) 3: 2026-11-07 10:00:02 [ERROR] net down: timeout\n    # the first error\n");
    let o = nerka(&["marks", "--add", "5", "--name", "again", "--by", "", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    // Changing one keeps who made it.
    nerka(&["marks", "--add", "3", "--note", "net down first", s(&f)]);
    let o = nerka(&["marks", "--json", s(&f)]);
    let marks = json_lines(&o);
    let get = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    assert_eq!(get(&marks[0], "author"), Value::from("ai"));
    assert_eq!(get(&marks[0], "note"), Value::from("net down first"));
    assert_eq!((get(&marks[1], "name"), get(&marks[1], "author")), (Value::from("again"), Value::Null));
    // The sidecar: the author in a fifth column, only for the agent's.
    let sidecar = std::fs::read_to_string(format!("{}.nerka-marks", s(&f))).unwrap();
    let rows: Vec<&str> = sidecar.lines().collect();
    assert!(rows[0].starts_with("3\tnet down first\tB1\t@") && rows[0].ends_with("\tai"), "{sidecar}");
    assert!(rows[1].starts_with("5\t\tagain\t@") && rows[1].matches('\t').count() == 3, "{sidecar}");
    // Queries see them.
    let o = nerka(&["filter", "-c", "bookmark ~ /first/", s(&f)]);
    assert_eq!(out(&o), "1\n");
    // Errors: a line the file hasn't, a name taken, nothing to remove.
    let o = nerka(&["marks", "--add", "9", s(&f)]);
    assert_eq!((o.status.code(), err(&o).as_str()), (Some(2), "nerka: --add 9: the file has lines 1 to 5\n"));
    let o = nerka(&["marks", "--add", "1", "--name", "Again", s(&f)]);
    assert!(err(&o).contains("another bookmark is called so"), "{}", err(&o));
    let o = nerka(&["marks", "--remove", "5", s(&f)]);
    assert!(o.status.success() && out(&o).is_empty(), "{}", err(&o));
    let o = nerka(&["marks", "--remove", "5", s(&f)]);
    assert_eq!(o.status.code(), Some(2));
}

/// Split a command line as a shell would for the guide's examples: words,
/// single quotes kept together.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '\'' => (quoted, any) = (!quoted, true),
            ' ' if !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => (cur, any) = (cur + &c.to_string(), true),
        }
    }
    if any {
        out.push(cur);
    }
    out
}

#[test]
fn every_command_of_the_agent_guide_runs() {
    // `nerka help agent` is what an agent learns nerka from: each of its
    // `nerka` commands must run (exit 0 or 1, not an error), with a user
    // who saved a check and a signal in nerka-gui.
    let d = dir("guide");
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(home.join("nerka/checks"), "errs: lines level >= ERROR; exists\n").unwrap();
    std::fs::write(home.join("nerka/signals"), "gps:enum=payload ~ /gps (?<gps>[a-z]+)/\n").unwrap();
    let nerka = |args: &[&str]| nerka_at(&home, args);
    let o = nerka(&["help", "agent"]);
    let guide = out(&o);
    assert!(guide.starts_with("# Analysing logs with nerka"), "{guide}");
    assert!(
        guide.contains("## The user's signals, lifecycles and checks") && guide.contains("- check errs\n"),
        "{guide}"
    );
    let skill = out(&nerka(&["help", "skill"]));
    assert!(skill.starts_with("---\nname: nerka\ndescription: ") && skill.ends_with(&guide));
    let dlt = dlt_file(&d);
    let log = log_file(&d);
    let mut ran = 0;
    for line in guide.lines().filter_map(|l| l.strip_prefix("    nerka ")) {
        // The command, not the words after it that say what it does.
        let cmd = line.split("   ").next().unwrap();
        let mut args: Vec<String> = Vec::new();
        for w in words(cmd) {
            match w.as_str() {
                "FILE" | "good.dlt" | "bad.dlt" => args.push(s(&dlt).to_owned()),
                "LINE" => args.push("2".into()),
                "QUERY_A" | "QUERY_B" => args.push("level >= WARN".into()),
                _ => args.push(w),
            }
        }
        // Bookmarks go next to a text file of the test's own.
        if args[0] == "marks" {
            *args.last_mut().unwrap() = s(&log).to_owned();
        }
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = nerka(&a);
        assert!(matches!(o.status.code(), Some(0 | 1)), "nerka {line}\n{}", err(&o));
        ran += 1;
    }
    assert!(ran >= 20, "{ran} commands found in the guide");
}

#[test]
fn text_from_stdin() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerka"))
        .args(["filter", "-c", "level >= ERROR", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(LOG.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "2\n"));
}

#[test]
fn help_on_nfd_and_fields() {
    // The agent's guide ends with the library's queries and their notes.
    let packs = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/packs");
    let o = nerka(&["--pack", packs, "help", "agent"]);
    assert!(out(&o).contains("## The user's query library"), "{}", out(&o));
    assert!(
        out(&o).contains("- `demo.warnings` [severity]: Warnings and worse, from every ECU.\n  `level >= WARN`"),
        "{}",
        out(&o)
    );
    let o = nerka(&["help", "nfd"]);
    // A checkout on Windows may give grammar.txt CRLF line ends; `out` has LF.
    let grammar = nerka_core::dsl::GRAMMAR.replace("\r\n", "\n");
    assert!(out(&o).contains(&grammar) && out(&o).contains("Examples"), "{}", out(&o));
    let d = dir("help");
    let o = nerka(&["help", "fields", s(&dlt_file(&d))]);
    assert!(out(&o).contains("\napid\ttext\tno\n") && out(&o).contains("payload\ttext\tyes"), "{}", out(&o));
    let o = nerka(&["help", "filter"]);
    assert!(out(&o).contains("Usage: nerka filter"), "{}", out(&o));
    let o = nerka(&["help", "nope"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn search_like_grep() {
    let d = dir("search");
    let f = log_file(&d);
    let o = nerka(&["search", "-i", "-c", "NET DOWN", s(&f)]);
    assert_eq!(out(&o), "2\n");
    let o = nerka(&["search", "-v", "-c", "INFO", s(&f)]);
    assert_eq!(out(&o), "3\n");
    let o = nerka(&["search", "-F", "-c", "91%", s(&f)]);
    assert_eq!(out(&o), "1\n");
    let o = nerka(&["search", "--in", "level >= ERROR", "-c", "timeout", s(&f)]);
    assert_eq!(out(&o), "2\n");
}

/// Owner, 2026-12-12: `-q` is the filter, in nerka as in nerka-gui (`--in`
/// is the same); a library query is picked with `--pick`, as in the GUI.
#[test]
fn q_is_the_filter_and_pick_a_library_query() {
    let d = dir("shared-args");
    let f = log_file(&d);
    let o = nerka(&["search", "-q", "level >= ERROR", "-c", "timeout", s(&f)]);
    assert_eq!(out(&o), "2\n");
    let o = nerka(&["search", "--query", "level >= ERROR", "-c", "timeout", s(&f)]);
    assert_eq!(out(&o), "2\n");
    let pack = d.join("net.nerka-pack");
    std::fs::write(&pack, "pack net\nquery timeouts  labels: net\n    /timeout/\n").unwrap();
    let picked = nerka(&["--pack", s(&pack), "expand", "--pick", "net.timeouts"]);
    assert_eq!(out(&picked), "(/timeout/)\n");
    let labelled = nerka(&["--pack", s(&pack), "expand", "--pick-label", "net"]);
    assert_eq!(out(&labelled), out(&picked));
    // The old `-r ID` (require) is gone: an error, not a silent filter.
    let o = nerka(&["--pack", s(&pack), "expand", "-r", "net.timeouts"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn lines_prints_a_one_based_range() {
    let d = dir("lines");
    let o = nerka(&["lines", s(&log_file(&d)), "2", "3"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("[WARN] disk") && out(&o).contains("[ERROR] net down"), "{}", out(&o));
    assert_eq!(out(&o).lines().count(), 2);
}

#[test]
fn query_errors_point_at_the_column_in_characters() {
    // Finding R5: the message's column and the caret agree after non-ASCII.
    let d = dir("errcol");
    let q = r#"raw ~ "żółw" AND lvl >= ERROR"#;
    let o = nerka(&["filter", q, s(&log_file(&d))]);
    assert_eq!(o.status.code(), Some(2));
    let e = err(&o);
    assert!(e.contains("unknown field 'lvl'") && e.contains("(at column 18)"), "{e}");
    let caret = e.lines().last().unwrap();
    assert_eq!(caret.find('^'), Some(2 + 17), "two spaces of indent, then the column: {e}");
}

#[test]
fn errors_exit_2_with_a_reason() {
    let d = dir("errors");
    let f = log_file(&d);
    let o = nerka(&["search", "(", s(&f)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("unclosed group"), "{}", err(&o));
    let missing = d.join("missing.log");
    let o = nerka(&["filter", "level >= ERROR", s(&missing)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("opening") && err(&o).contains("missing.log"), "{}", err(&o));
    // Bad usage is clap's: exit 2.
    let o = nerka(&["filter"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn dlt_fields_are_listed_and_filtered() {
    let d = dir("dlt");
    let f = dlt_file(&d);
    let o = nerka(&["open", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    let fields = out(&o).lines().find(|l| l.starts_with("fields:")).map(str::to_owned).unwrap_or_default();
    for name in ["ecu", "apid", "ctid", "payload"] {
        assert!(fields.contains(name), "{fields}");
    }
    let o = nerka(&["filter", "-c", "apid == NAV AND level >= WARN", s(&f)]);
    assert_eq!(out(&o), "2\n");
    let o = nerka(&["filter", "-N", "apid == COM AND payload ~ /link/", s(&f)]);
    let rows: Vec<_> = out(&o).lines().map(str::to_owned).collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].contains("link down") && rows[1].contains("link up"), "{rows:?}");
}

/// The DLT file's messages (storage headers dropped) as UDP datagrams to
/// `port` in a pcap.
fn dlt_pcap(d: &Path, port: u16) -> PathBuf {
    let dlt = std::fs::read(dlt_file(d)).unwrap();
    let mut payloads = Vec::new();
    let mut pos = 0;
    while pos + 20 <= dlt.len() {
        let len = u16::from_be_bytes([dlt[pos + 18], dlt[pos + 19]]) as usize;
        payloads.push(dlt[pos + 16..pos + 16 + len].to_vec());
        pos += 16 + len;
    }
    udp_pcap(&d.join("trace.pcap"), port, &payloads)
}

/// A pcap of IPv4 / UDP datagrams to `port`, one per payload.
fn udp_pcap(p: &Path, port: u16, payloads: &[Vec<u8>]) -> PathBuf {
    let mut out = Vec::new();
    out.extend_from_slice(&0xa1b2_c3d4u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    for x in [0u32, 0, 262_144, 1] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    for payload in payloads {
        let mut f = vec![2; 12];
        f.extend_from_slice(&[0x08, 0x00, 0x45, 0]);
        f.extend_from_slice(&((28 + payload.len()) as u16).to_be_bytes());
        f.extend_from_slice(&[0, 1, 0, 0, 64, 17, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2]);
        f.extend_from_slice(&50000u16.to_be_bytes());
        f.extend_from_slice(&port.to_be_bytes());
        f.extend_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(payload);
        for x in [0u32, 0, f.len() as u32, f.len() as u32] {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.extend_from_slice(&f);
    }
    std::fs::write(p, out).unwrap();
    p.to_path_buf()
}

/// The example definitions in `examples/protocols` stay valid: the sensor
/// one as README shows it, the DLT one in the test above.
#[test]
fn the_example_sensor_definition_reads_as_documented() {
    let d = dir("sensor");
    // sensor u2, seq u4, kind u1, value s2 (tenths), a note: little-endian.
    let reading = |sensor: u16, seq: u32, kind: u8, value: i16, note: &str| {
        let mut m = sensor.to_le_bytes().to_vec();
        m.extend_from_slice(&seq.to_le_bytes());
        m.push(kind);
        m.extend_from_slice(&value.to_le_bytes());
        m.extend_from_slice(note.as_bytes());
        m
    };
    let payloads = [
        reading(7, 1, 1, 215, "ok"),
        reading(7, 2, 2, 953, "ciśnienie"),
        reading(8, 3, 2, 412, ""),
        reading(8, 4, 1, -40, "cold"),
        reading(9, 5, 1, 921, "fan on"),
    ];
    let pcap = udp_pcap(&d.join("sensor.pcap"), 41000, &payloads);
    let ksy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/protocols/sensor.ksy");
    let o = nerka(&["--protocol", s(&ksy), "filter", "kind == pressure AND value > 90", s(&pcap)]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].starts_with("2:") && lines[0].ends_with("\t7\tpressure\t95.3\tciśnienie"), "{}", lines[0]);
    // Only a temperature over 90.0 is an error, not a pressure (95.3).
    let o = nerka(&["--protocol", s(&ksy), "filter", "level >= ERROR", s(&pcap)]);
    assert!(out(&o).starts_with("5:") && out(&o).lines().count() == 1, "{}{}", out(&o), err(&o));
    let o = nerka(&["--protocol", s(&ksy), "filter", "-c", "value < 0 AND note == cold", s(&pcap)]);
    assert_eq!(out(&o), "1\n", "{}", err(&o));
}

#[test]
fn a_protocol_definition_reads_a_capture() {
    let d = dir("ksy");
    let pcap = dlt_pcap(&d, 40000);
    let ksy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/protocols/dlt.ksy");
    let def = ["--protocol", s(&ksy), "--protocol-port", "DLTK=40000"];
    let o = nerka(&[&def[..], &["filter", "-c", "proto == DLTK AND apid == NAV AND level >= WARN", s(&pcap)]].concat());
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "2\n");
    // Without the definition the port carries nothing Nerka reads.
    let o = nerka(&["filter", "-c", "level >= WARN", s(&pcap)]);
    assert_eq!(out(&o), "0\n", "{}", err(&o));
    // Rules for native DLT too: the same datagrams, its reader.
    let o = nerka(&["--route", "dlt:port=40000,dst=10.0.0.0/8", "filter", "-c", "proto == DLT", s(&pcap)]);
    assert_eq!(out(&o), "6\n", "{}", err(&o));
    let o = nerka(&["--route", "DLT:port=40000,src=192.168.0.0/16", "filter", "-c", "level >= WARN", s(&pcap)]);
    assert_eq!(out(&o), "0\n", "a rule on another source matches nothing: {}", err(&o));
    let o = nerka(&[&def[..], &["--disable-protocol", "DLTK", "filter", "-c", "level >= WARN", s(&pcap)]].concat());
    assert_eq!(out(&o), "0\n", "{}", err(&o));
    // A rule for a name no protocol has, a bad rule, a broken definition:
    // exit 2 with why.
    let o = nerka(&["--protocol", s(&ksy), "--protocol-port", "OTHER=1", "open", s(&pcap)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("no protocol is named OTHER"), "{}", err(&o));
    let o = nerka(&["--route", "DLT:port=1,vlan=9999", "open", s(&pcap)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("--route DLT:port=1,vlan=9999: VLAN id 9999 isn't 1 to 4094"), "{}", err(&o));
    let broken = d.join("broken.ksy");
    std::fs::write(&broken, "meta: { id: x }\nseq:\n  - { id: a, type: u3 }\n").unwrap();
    let o = nerka(&["--protocol", s(&broken), "open", s(&pcap)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("broken.ksy: line 3, column 5: there is no type `u3` here"), "{}", err(&o));
}

#[test]
fn checks_report_issues_and_strict_fails() {
    let d = dir("check");
    let f = dlt_file(&d);
    let spec = "errs: lines level >= ERROR; exists";
    let o = nerka(&["--check", spec, "check", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("errs") && out(&o).contains("2x"), "{}", out(&o));
    let o = nerka(&["--check", spec, "check", "--strict", s(&f)]);
    assert_eq!(o.status.code(), Some(1), "--strict fails on an issue");
    let o = nerka(&["--check", "none: lines apid == XYZ; exists", "check", "--strict", s(&f)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let o = nerka(&["--check", spec, "check", "--json", s(&f)]);
    assert!(out(&o).trim_start().starts_with(['{', '[']) && out(&o).contains("\"errs\""), "{}", out(&o));
}

/// `nerka` with its own config home, `home/nerka` (Windows and Unix).
fn nerka_at(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nerka"))
        .args(args)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_CACHE_HOME", home)
        .output()
        .expect("run nerka")
}

#[test]
fn what_the_user_saved_is_used() {
    // nerka-gui's saved checks, signals and lifecycles count here as in the
    // user's window (unless --no-saved), so an agent sees what they see.
    let d = dir("saved");
    let f = dlt_file(&d);
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    let checks = "errs: lines level >= ERROR; exists\noff warns: lines level == WARN; exists\nnot a check\n";
    std::fs::write(home.join("nerka/checks"), checks).unwrap();
    let signals =
        "gps:enum=payload ~ /gps (?<gps>[a-z]+)/\nlifecycle nav: lines apid == NAV; start payload ~ /route ok/\n";
    std::fs::write(home.join("nerka/signals"), signals).unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    // The checks that are on run; a line that isn't a check is said, not fatal.
    let o = run(&["check", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("errs\t") && out(&o).contains("2x") && !out(&o).contains("warns"), "{}", out(&o));
    assert!(err(&o).contains("line 3: ") && err(&o).contains("(left out)"), "{}", err(&o));
    // One that is off runs when named.
    let o = run(&["check", "-n", "warns", s(&f)]);
    assert!(o.status.success() && out(&o).contains("warns\t") && out(&o).contains("2x"), "{}{}", out(&o), err(&o));
    // A --check of the same name replaces the saved one.
    let o = run(&["--check", "errs: lines apid == XYZ; exists", "check", "--strict", s(&f)]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    // Saved signals and lifecycles in queries and commands.
    let o = run(&["filter", "-c", "@gps.event == lost", s(&f)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "1\n"), "{}", err(&o));
    let o = run(&["lifecycles", "--json", s(&f)]);
    assert!(o.status.success() && out(&o).contains("nav"), "{}{}", out(&o), err(&o));
    // nerka open lists them, and says which are the command line's.
    let o = run(&["--check", "mine: lines level >= WARN; exists", "open", "--json", s(&f)]);
    let v = out(&o);
    assert!(v.contains("\"defined\"") && v.contains("\"gps\"") && v.contains("\"nav\""), "{v}");
    assert!(v.contains("\"mine\"") && v.contains("\"given\"") && v.contains("\"saved\""), "{v}");
    let o = run(&["open", s(&f)]);
    assert!(out(&o).contains("checks:      errs (saved), warns (saved, off)"), "{}", out(&o));
    // --no-saved: only the command line.
    let o = run(&["--no-saved", "check", s(&f)]);
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
    let o = run(&["--no-saved", "filter", "-c", "@gps.event == lost", s(&f)]);
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
}

/// A saved lifecycle whose library query isn't loaded is left out, said;
/// the command goes on.
#[test]
fn a_saved_lifecycle_without_its_pack_is_left_out() {
    let d = dir("saved-life");
    let f = dlt_file(&d);
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(home.join("nerka/signals"), "lifecycle nav: lines apid == NAV; start {nope.boot}\n").unwrap();
    let o = nerka_at(&home, &["filter", "-c", "apid == NAV", s(&f)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "3\n"), "{}", err(&o));
    assert!(err(&o).contains("saved lifecycle 'nav'") && err(&o).contains("(left out)"), "{}", err(&o));
}

/// A saved lifecycle or check that can't run on this file is left out,
/// said, as `summary` does; named with `-n`, it is an error (review
/// 2026-11-28 R13).
#[test]
fn a_saved_item_that_cant_run_here_is_left_out() {
    let d = dir("saved-cant-run");
    let f = dlt_file(&d);
    let home = d.join("home");
    let cfg = home.join("nerka");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(
        cfg.join("signals"),
        "lifecycle nav: lines apid == NAV; start payload ~ /route ok/\nlifecycle odd: lines nofield == 1; reset uptime\n",
    )
    .unwrap();
    std::fs::write(
        cfg.join("checks"),
        "errs: lines level >= ERROR; exists\norphan: lines level >= ERROR; exists; per gone\n",
    )
    .unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    let o = run(&["lifecycles", s(&f)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(out(&o).contains("nav\t1"), "{}", out(&o));
    assert!(err(&o).contains("'odd'") && err(&o).contains("(left out)"), "{}", err(&o));
    assert_eq!(run(&["lifecycles", "-n", "odd", s(&f)]).status.code(), Some(2));
    let o = run(&["check", s(&f)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(out(&o).contains("errs\t"), "{}", out(&o));
    assert!(err(&o).contains("'orphan'") && err(&o).contains("(left out)"), "{}", err(&o));
    assert_eq!(run(&["check", "-n", "orphan", s(&f)]).status.code(), Some(2));
}

#[test]
fn how_the_user_reads_captures_is_used() {
    // Settings → Captures (ports, rules, protocols off) and the protocol
    // definitions loaded there count here too; the command line's win.
    let d = dir("saved-reading");
    let pcap = dlt_pcap(&d, 40000);
    let home = d.join("home");
    let cfg = home.join("nerka");
    std::fs::create_dir_all(cfg.join("protocols")).unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    let count = |args: &[&str]| {
        let o = run(args);
        assert!(matches!(o.status.code(), Some(0 | 1)), "{args:?}: {}", err(&o));
        out(&o)
    };
    let warn = ["filter", "-c", "level >= WARN", s(&pcap)];
    assert_eq!(count(&warn), "0\n", "nothing saved: port 40000 carries nothing read");
    std::fs::write(cfg.join("prefs"), "dlt_ports=3490 40000\n").unwrap();
    assert_eq!(count(&warn), "4\n", "DLT's ports as saved");
    assert_eq!(count(&[&["--dlt-port", "3490"][..], &warn].concat()), "0\n", "--dlt-port replaces them");
    // A protocol off in Settings; a rule for it on the command line reads it.
    std::fs::write(cfg.join("prefs"), "dlt_ports=40000\ndisabled_protocols=DLT\n").unwrap();
    assert_eq!(count(&warn), "0\n");
    assert_eq!(count(&[&["--route", "DLT:40000"][..], &warn].concat()), "4\n");
    // A definition loaded in Settings, with its saved rule.
    let ksy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/protocols/dlt.ksy");
    std::fs::copy(&ksy, cfg.join("protocols/dlt.ksy")).unwrap();
    std::fs::write(cfg.join("prefs"), "route=DLTK:port=40000\n").unwrap();
    assert_eq!(count(&["filter", "-c", "proto == DLTK AND level >= WARN", s(&pcap)]), "4\n");
    // A broken one is said and left out; the rest goes on.
    std::fs::write(cfg.join("protocols/broken.ksy"), "meta: { id: x }\nseq:\n  - { id: a, type: u3 }\n").unwrap();
    let o = run(&["filter", "-c", "proto == DLTK", s(&pcap)]);
    assert_eq!(out(&o), "6\n", "{}", err(&o));
    assert!(err(&o).contains("broken.ksy: ") && err(&o).contains("(left out)"), "{}", err(&o));
    // --no-saved: none of it.
    assert_eq!(count(&[&["--no-saved"][..], &warn].concat()), "0\n");
}

#[test]
fn what_the_user_chose_for_a_file_is_used() {
    // nerka-gui remembers per file how it is split, a profile forced on it,
    // its offset (Records…, Files); a command on that file does the same.
    let d = dir("saved-memo");
    let log = std::path::absolute(d.join("app.log")).unwrap();
    std::fs::write(&log, "2025-10-18 00:00:00.500 INFO a\n\tmore\n2025-10-18 00:00:01.500 ERROR b\n").unwrap();
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    let memo = format!("start=/^\\d{{4}}-/\t{p}\noffset=+10s\t{p}\n", p = log.display());
    std::fs::write(home.join("nerka/records"), memo).unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    let o = run(&["open", s(&log)]);
    assert!(out(&o).contains("lines:       2\n") && out(&o).contains("moved +10s"), "{}{}", out(&o), err(&o));
    // Given relative, it is the same file.
    let o = Command::new(env!("CARGO_BIN_EXE_nerka"))
        .args(["open", "app.log"])
        .current_dir(&d)
        .env("APPDATA", &home)
        .env("XDG_CONFIG_HOME", &home)
        .output()
        .unwrap();
    assert!(out(&o).contains("lines:       2\n"), "{}{}", out(&o), err(&o));
    // The command line's own choices win; `lines` reads lines.
    assert!(out(&run(&["--records", "lines", "open", s(&log)])).contains("lines:       3\n"));
    assert_eq!(out(&run(&["lines", s(&log), "2", "2"])), "2:\tmore\n");
    assert!(out(&run(&["--no-saved", "open", s(&log)])).contains("lines:       3\n"));
}

#[test]
fn an_agents_signals_on_a_file_are_used() {
    // An agent's signals defined in a window are remembered per file, and
    // count for commands on that file (`from: agent` in open).
    let d = dir("saved-agent");
    let f = std::path::absolute(dlt_file(&d)).unwrap();
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(
        home.join("nerka/agent-signals"),
        format!("gps:enum=payload ~ /gps (?<gps>[a-z]+)/\t{}\n", f.display()),
    )
    .unwrap();
    let o = nerka_at(&home, &["filter", "-c", "@gps.event == lost", s(&f)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "1\n"), "{}", err(&o));
    let o = nerka_at(&home, &["open", "--json", s(&f)]);
    assert!(out(&o).contains("\"agent\""), "{}", out(&o));
    let other = std::path::absolute(log_file(&d)).unwrap();
    let o = nerka_at(&home, &["filter", "-c", "@gps.event == lost", s(&other)]);
    assert_eq!(o.status.code(), Some(2), "not on another file: {}", out(&o));
}

#[test]
fn an_agents_signals_stay_on_their_own_files_in_compare() {
    // Review 2026-11-28, R11: the files opened during a run all counted, so
    // a signal an agent defined on a.log was there on b.log's side too.
    let d = dir("saved-agent-compare");
    let (a, b) = (std::path::absolute(d.join("a.log")).unwrap(), std::path::absolute(d.join("b.log")).unwrap());
    let text = "2025-10-18 10:00:00.000 INFO v=1\n2025-10-18 10:00:01.000 INFO v=9\n";
    std::fs::write(&a, text).unwrap();
    std::fs::write(&b, text).unwrap();
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(home.join("nerka/agent-signals"), format!("v=/v=(?<v>\\d+)/\t{}\n", a.display())).unwrap();
    // On a.log alone it is there.
    let o = nerka_at(&home, &["filter", "-c", "@v > 5", s(&a)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "1\n"), "{}", err(&o));
    // Not on b.log, alone or on b's side of a compare: an error naming @v.
    let o = nerka_at(&home, &["filter", "-c", "@v > 5", s(&b)]);
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
    let o = nerka_at(&home, &["compare", "--in", "@v > 5", s(&a), s(&b)]);
    assert_eq!(o.status.code(), Some(2), "b has no @v: {}{}", out(&o), err(&o));
    assert!(err(&o).contains("@v"), "{}", err(&o));
}

#[test]
fn a_saved_fibex_that_is_gone_is_said() {
    let d = dir("saved-fibex");
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(
        home.join("nerka/prefs"),
        format!("fibex_autoload=true\nfibex_file={}\n", d.join("gone.xml").display()),
    )
    .unwrap();
    let o = nerka_at(&home, &["filter", "-c", "level >= ERROR", s(&dlt_file(&d))]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "2\n"), "{}", err(&o));
    assert!(err(&o).contains("gone.xml isn't there (left out)"), "{}", err(&o));
}

#[test]
fn several_files_open_in_the_order_they_start() {
    // As nerka-gui opens them: files that know their times by their first
    // time; with a file that has none, in the order given.
    let d = dir("order");
    let (late, early, plain) = (d.join("late.log"), d.join("early.log"), d.join("plain.log"));
    std::fs::write(&late, "2025-10-18 10:00:00.000 INFO late one\n").unwrap();
    std::fs::write(&early, "2025-10-18 09:00:00.000 INFO early one\n").unwrap();
    std::fs::write(&plain, "INFO no time here\n").unwrap();
    let o = nerka(&["filter", "level >= INFO", s(&late), s(&early)]);
    let text = out(&o);
    assert!(text.find("early one").unwrap() < text.find("late one").unwrap(), "{text}{}", err(&o));
    let o = nerka(&["filter", "level >= INFO", s(&late), s(&plain), s(&early)]);
    let text = out(&o);
    let at = |w: &str| text.find(w).unwrap_or_else(|| panic!("{w} in {text}"));
    assert!(at("late one") < at("no time") && at("no time") < at("early one"), "{text}");
}

#[test]
fn a_summary_of_lifecycles_checks_and_a_preset() {
    // One report: the file, each lifecycle's runs with the checks' issues
    // in them, the checks' results; a preset adds its filter's lines.
    let d = dir("summary");
    let f = dlt_file(&d);
    let home = d.join("home");
    let cfg = home.join("nerka");
    std::fs::create_dir_all(cfg.join("packs")).unwrap();
    std::fs::create_dir_all(cfg.join("presets")).unwrap();
    std::fs::write(cfg.join("signals"), "lifecycle nav: lines apid == NAV; start payload ~ /route ok/\n").unwrap();
    std::fs::write(cfg.join("checks"), "errs: lines level >= ERROR; exists; per nav\nn: lines apid == COM; count\n")
        .unwrap();
    std::fs::write(cfg.join("packs/t.nerka-pack"), "pack t\n\nquery warn\n    level >= WARN\n").unwrap();
    std::fs::write(
        cfg.join("presets/warnings.nerka-preset"),
        "preset warnings\nnode include query t.warn\nfilter selection\n",
    )
    .unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    let o = run(&["summary", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    for want in
        ["6 lines", "levels:      error 2, warn 2, info 2", "lifecycles:  nav: ", "issues: errs 2x", "errs ", "n "]
    {
        assert!(text.contains(want), "{want} in {text}");
    }
    assert!(text.contains("line 2: ") && text.ends_with("issues:      2\n"), "{text}");
    // A preset by name: its filter's lines, overall and per run.
    let o = run(&["summary", "--preset", "warnings", s(&f)]);
    assert!(
        out(&o).contains("preset:      warnings: 4 lines") && out(&o).contains(", preset 4"),
        "{}{}",
        out(&o),
        err(&o)
    );
    // A preset file with a typed filter.
    let file = d.join("typed.nerka-preset");
    std::fs::write(&file, "preset typed\nfilter query apid == COM\n").unwrap();
    let o = run(&["summary", "--preset", s(&file), "--json", s(&f)]);
    let v = out(&o);
    assert!(v.contains("\"preset\":{\"name\":\"typed\"") && v.contains("\"lines\":3}"), "{v}{}", err(&o));
    assert!(
        v.contains("\"preset_lines\":3")
            && v.ends_with(
                "\"issues\":2}
"
            ),
        "{v}"
    );
    // A selection the Filter box didn't hold only colours: every line, as
    // in the window (owner, 2026-12-10); a query not loaded is left out.
    let file = d.join("unfiltered.nerka-preset");
    std::fs::write(&file, "preset unfiltered\nnode include query t.warn\nnode include query t.gone\n").unwrap();
    let o = run(&["summary", "--preset", s(&file), s(&f)]);
    assert!(out(&o).contains("preset:      unfiltered: 6 lines"), "{}{}", out(&o), err(&o));
    assert!(err(&o).contains("not loaded: t.gone (left out)"), "{}", err(&o));
    // --strict fails on an issue; --no-saved: no lifecycles, checks or presets.
    assert_eq!(run(&["summary", "--strict", s(&f)]).status.code(), Some(1));
    let o = run(&["--no-saved", "summary", s(&f)]);
    assert!(
        out(&o).contains("lifecycles:  none defined") && out(&o).contains("checks:      none defined"),
        "{}",
        out(&o)
    );
    assert_eq!(run(&["--no-saved", "summary", "--preset", "warnings", s(&f)]).status.code(), Some(2));
}

#[test]
fn check_numbers_lines_by_the_file() {
    // As every other output: a record by its file's first line, not its
    // row in the view (review 2026-11-28: `check` said line 2, `summary` 4).
    let d = dir("check-lines");
    let f = d.join("rec.log");
    std::fs::write(
        &f,
        "2025-10-18 10:00:00 INFO a\n  x\n  y\n2025-10-18 10:00:01 ERROR b\n  z\n2025-10-18 10:00:02 INFO c\n",
    )
    .unwrap();
    let args = ["--no-saved", "--records", r"start=/^\d{4}-/", "--check", "err: lines level >= ERROR; exists"];
    let o = nerka(&[&args[..], &["check", "-e", "1", s(&f)]].concat());
    assert!(out(&o).contains("\tline 4: "), "{}{}", out(&o), err(&o));
    let o = nerka(&[&args[..], &["check", "--json", "-e", "1", s(&f)]].concat());
    assert!(out(&o).contains("\"lines\":[{\"line\":4}]"), "{}{}", out(&o), err(&o));
}

#[test]
fn a_bookmark_in_a_view_of_several_files_is_its_files() {
    // The second file's bookmark is found there, and the first file's
    // isn't found again in the second (review 2026-11-28).
    let (d1, d2) = (dir("bm-one"), dir("bm-two"));
    let (a, b) = (dlt_file(&d1), dlt_file(&d2));
    let o = nerka(&["marks", "--add", "2", "--note", "x", s(&b)]);
    assert!(o.status.success(), "{}", err(&o));
    let o = nerka(&["--no-saved", "filter", "-c", "bookmark", s(&a), s(&b)]);
    assert_eq!(out(&o), "1\n", "{}", err(&o));
    let o = nerka(&["--no-saved", "filter", "--json", "bookmark", s(&a), s(&b)]);
    assert!(out(&o).contains("\"line\":2") && out(&o).contains("bm-two"), "{}", out(&o));
}

#[test]
fn times_and_merging_follow_what_the_user_saved() {
    // nerka-gui's Times → Show and its tabs' Sort by time count here too
    // (nothing saved: local, as the window); --utc /
    // --local-time, --merge / --keep-order and --no-saved win. Compared with
    // the command line's own choices, so it holds in any time zone.
    let (d, d2) = (dir("saved-times"), dir("saved-times-2"));
    let (a, b) = (dlt_file(&d), dlt_file(&d2));
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    let run = |args: &[&str]| out(&nerka_at(&home, args));
    let q = ["filter", "level >= ERROR", s(&a)];
    let utc = run(&[&["--no-saved", "--utc"][..], &q].concat());
    let local = run(&[&["--no-saved", "--local-time"][..], &q].concat());
    assert_eq!(run(&q), local, "nothing saved: local, the window's default");
    assert_eq!(run(&[&["--no-saved"][..], &q].concat()), local);
    std::fs::write(home.join("nerka/prefs"), "local_time=false\n").unwrap();
    assert_eq!(run(&q), utc, "as the window shows times");
    assert_eq!(run(&[&["--local-time"][..], &q].concat()), local);
    assert_eq!(run(&[&["--no-saved"][..], &q].concat()), local);
    // JSON's `time` is UTC whatever is shown (a DLT line's `raw` is its
    // text as shown, its time column included).
    let json = ["filter", "--json", "level >= ERROR", s(&a)];
    for v in [run(&json), run(&[&["--no-saved"][..], &json].concat())] {
        assert!(v.contains("\"time\":\"2025-10-18T00:00:01.000000Z\""), "{v}");
    }
    // Merged by time when the window's tabs last were.
    let two = ["filter", "level >= INFO", s(&a), s(&b)];
    let merged = run(&[&["--no-saved", "--merge"][..], &two].concat());
    let apart = run(&[&["--no-saved"][..], &two].concat());
    assert_ne!(merged, apart);
    std::fs::write(home.join("nerka/prefs"), "merge_by_time=true\n").unwrap();
    assert_eq!(run(&two), merged);
    assert_eq!(run(&[&["--keep-order"][..], &two].concat()), apart);
    // summary says which zone it shows.
    assert!(run(&["--utc", "summary", s(&a)]).contains(", UTC)"));
    assert!(run(&["--local-time", "summary", s(&a)]).contains(", local time)"));
}

#[test]
fn a_presets_checks_and_lifecycles_are_the_summarys() {
    // A preset names the checks and lifecycles its tab had on
    // (references): `summary --preset` runs those, a saved one switched off
    // too, and leaves the others out; a --check stays; a name not saved is said.
    let d = dir("summary-refs");
    let f = dlt_file(&d);
    let home = d.join("home");
    let cfg = home.join("nerka");
    std::fs::create_dir_all(cfg.join("presets")).unwrap();
    std::fs::write(
        cfg.join("signals"),
        "lifecycle nav: lines apid == NAV; start payload ~ /route ok/\noff lifecycle com: lines apid == COM; start payload ~ /retry/\n",
    )
    .unwrap();
    std::fs::write(cfg.join("checks"), "errs: lines level >= ERROR; exists\noff warns: lines level == WARN; exists\n")
        .unwrap();
    std::fs::write(cfg.join("presets/p.nerka-preset"), "preset p\nchecks warns gone\nlifecycles com\n").unwrap();
    let run = |args: &[&str]| nerka_at(&home, args);
    // Without the preset: the saved flags (nav, errs).
    let o = run(&["summary", s(&f)]);
    assert!(
        out(&o).contains("lifecycles:  nav: ") && out(&o).contains("errs ") && !out(&o).contains("warns "),
        "{}",
        out(&o)
    );
    let o = run(&["summary", "--preset", "p", s(&f)]);
    let text = out(&o);
    assert!(text.contains("lifecycles:  com: ") && !text.contains("lifecycles:  nav"), "{text}");
    assert!(text.contains("warns ") && !text.contains("errs "), "{text}");
    assert!(err(&o).contains("preset 'p': no saved check 'gone' (left out)"), "{}", err(&o));
    // A --check of the command line stays.
    let o = run(&["--check", "mine: lines level >= INFO; exists", "summary", "--preset", "p", s(&f)]);
    assert!(out(&o).contains("mine ") && out(&o).contains("warns "), "{}", out(&o));
    // Plain signals too (owner, 2026-11-29): a signal saved off that the
    // preset names is on, so a check using it runs.
    std::fs::write(cfg.join("signals"), "off retr:enum=/(?<retr>retry)/\n").unwrap();
    std::fs::write(cfg.join("checks"), "rt: lines @retr == retry; exists\n").unwrap();
    std::fs::write(cfg.join("presets/s.nerka-preset"), "preset s\nchecks rt\nsignals retr\n").unwrap();
    let o = run(&["summary", "--preset", "s", s(&f)]);
    assert!(out(&o).contains("rt ") && out(&o).contains("issue"), "{}\n{}", out(&o), err(&o));
    let o = run(&["summary", s(&f)]);
    assert!(out(&o).contains("unknown signal '@retr'"), "saved off, no preset: {}", out(&o));
}

#[test]
fn export_and_import_a_settings_bundle() {
    let d = dir("bundle");
    let (mine, theirs) = (d.join("mine"), d.join("theirs"));
    let cfg = mine.join("nerka");
    std::fs::create_dir_all(cfg.join("packs")).unwrap();
    std::fs::write(cfg.join("packs/vision.nerka-pack"), "pack vision\n\nquery cam\n    apid == CAM\n").unwrap();
    std::fs::write(cfg.join("checks"), "storm: lines level >= ERROR; rate 25 per 1s\nlost: lines /x/; exists\n")
        .unwrap();
    let bundle = d.join("mine.nerka-bundle");
    let o = nerka_at(&mine, &["export", "-o", s(&bundle), "--only", "packs", "--only", "check:storm"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(err(&o), "nerka: exported 1 pack, 1 check\n");
    let text = std::fs::read_to_string(&bundle).unwrap();
    assert!(text.starts_with("nerka-bundle 1\n"), "{text}");
    assert!(text.contains("@@ check storm format 1\n") && !text.contains("lost"), "{text}");
    // An earlier nerka's folder got its format file.
    assert!(cfg.join("format").is_file());

    // Theirs has another storm.
    let tcfg = theirs.join("nerka");
    std::fs::create_dir_all(&tcfg).unwrap();
    std::fs::write(tcfg.join("checks"), "storm: lines level >= WARN; exists\n").unwrap();
    let o = nerka_at(&theirs, &["import", "--dry-run", s(&bundle)]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        out(&o),
        "new        pack vision: add\ndifferent  check storm: keep both (as storm_imported)\ndry run: 2 items would be written\n"
    );
    assert!(!tcfg.join("packs").exists());
    let o = nerka_at(&theirs, &["import", s(&bundle)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).ends_with("imported: 1 added, 1 kept both\n"), "{}", out(&o));
    assert_eq!(
        std::fs::read_to_string(tcfg.join("checks")).unwrap(),
        "storm: lines level >= WARN; exists\nstorm_imported: lines level >= ERROR; rate 25 per 1s\n"
    );
    let o = nerka_at(&theirs, &["packs"]);
    assert!(out(&o).starts_with("vision  ("), "{}", out(&o));
    // Taking theirs replaces the line.
    let o = nerka_at(&theirs, &["import", "--conflicts", "theirs", s(&bundle)]);
    assert!(out(&o).contains("same       pack vision: —\n"), "{}", out(&o));
    assert!(out(&o).contains("imported: 1 replaced (replaced ones backed up to "), "{}", out(&o));
    let checks = std::fs::read_to_string(tcfg.join("checks")).unwrap();
    assert!(checks.starts_with("storm: lines level >= ERROR; rate 25 per 1s\n"), "{checks}");
}

#[test]
fn import_says_what_it_cant_read() {
    let d = dir("bundle-bad");
    let home = d.join("home");
    let bad = d.join("bad.nerka-bundle");
    std::fs::write(&bad, "nerka-bundle 1\n@@ check ok format 1\nok: lines /x/; exists\n@@ check no format 9\nno: x\n")
        .unwrap();
    let o = nerka_at(&home, &["import", s(&bad)]);
    assert_eq!(o.status.code(), Some(1));
    assert!(out(&o).contains("new        check ok: add\n"), "{}", out(&o));
    assert!(out(&o).contains("invalid    check no: made by a newer nerka: check format 9"), "{}", out(&o));
    assert_eq!(err(&o), "nerka: 1 invalid item(s) not imported\n");
    assert!(std::fs::read_to_string(home.join("nerka/checks")).unwrap().contains("ok: lines /x/; exists"));
    std::fs::write(&bad, "pack vision\n").unwrap();
    let o = nerka_at(&home, &["import", s(&bad)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("bad.nerka-bundle:1:1: not a nerka bundle"), "{}", err(&o));
    let o = nerka_at(&home, &["export", "--only", "prefs"]);
    assert!(
        err(&o).contains("--only prefs: 'prefs' isn't pack, preset, plot, check, signal or profile"),
        "{}",
        err(&o)
    );
    let o = nerka_at(&home, &["export", "--only", "check:nope"]);
    assert!(err(&o).contains("--only check:nope: no such check"), "{}", err(&o));
}

/// Review 2026-11-09, R6: several files as one view, as the GUI opens
/// them: one after another, or merged by time; each line as FILE:LINE:
/// with its file's own line number; `file` is a field.
#[test]
fn several_files_are_one_view() {
    let d = dir("several");
    let a = dlt_file(&d);
    let a2 = d.join("a.dlt");
    std::fs::rename(&a, &a2).unwrap();
    // The same messages half a second later each.
    let b = d.join("b.dlt");
    let mut buf = Vec::new();
    for (i, apid) in ["NAV", "NAV", "COM", "COM", "NAV", "COM"].into_iter().enumerate() {
        let mut m = Msg::log(Level::Info, "ECU2", apid, "MAIN", vec![Value::Str(format!("b {i}")).into()]);
        m.secs += i as u32;
        m.usecs = 500_000;
        m.encode(&mut buf);
    }
    std::fs::write(&b, buf).unwrap();
    let (a, b) = (s(&a2), s(&b));
    // (file, line) of each printed line; a path may hold a `:` (`C:`).
    let lines = |o: &Output| {
        out(o)
            .lines()
            .map(|l| {
                let f = [a, b].into_iter().find(|f| l.starts_with(&format!("{f}:"))).expect("a file first");
                (f.to_owned(), l[f.len() + 1..].split(':').next().unwrap().to_owned())
            })
            .collect::<Vec<_>>()
    };
    let o = nerka(&["filter", "apid == NAV", a, b]);
    assert!(o.status.success(), "{}", err(&o));
    let at = |f: &str, l: &str| (f.to_owned(), l.to_owned());
    assert_eq!(lines(&o), [at(a, "1"), at(a, "2"), at(a, "5"), at(b, "1"), at(b, "2"), at(b, "5")]);
    // Merged by time: interleaved, each still with its own line.
    let o = nerka(&["--merge", "filter", "apid == NAV", a, b]);
    assert_eq!(lines(&o), [at(a, "1"), at(b, "1"), at(a, "2"), at(b, "2"), at(a, "5"), at(b, "5")]);
    let o = nerka(&["filter", "-c", "file == b.dlt AND apid == COM", a, b]);
    assert_eq!(
        out(&o),
        "3
"
    );
    let o = nerka(&["search", "-N", "link up", a, b]);
    // `-N`: the file, no line number.
    let printed = out(&o);
    let rest = printed.strip_prefix(&format!("{a}:")).expect("the file first");
    assert!(!rest.split(':').next().unwrap().chars().all(|c| c.is_ascii_digit()), "-N drops the line: {printed}");
    let o = nerka(&["open", a, b]);
    assert!(
        out(&o).starts_with(&format!(
            "files:       {a}, {b}
"
        )),
        "{}",
        out(&o)
    );
    // A check on times over files whose times overlap: said (owner,
    // 2026-11-10: warn only); merged by time, the times don't go back.
    let o = nerka(&["--check", "r: lines apid == NAV; rate 5 per 1s", "check", "--json", a, b]);
    assert!(err(&o).contains("time goes backward in this view: rate, gap and then / missing expect"), "{}", err(&o));
    assert!(out(&o).contains("\"times_go_back\":true"), "{}", out(&o));
    let o = nerka(&["--merge", "--check", "r: lines apid == NAV; rate 5 per 1s", "check", a, b]);
    assert!(!err(&o).contains("time goes backward"), "{}", err(&o));
    // Files that don't go together are refused, saying why: text without a
    // time and DLT; text and JSON.
    let plain = d.join("plain.log");
    std::fs::write(&plain, "boot ok\nWARN disk\n").unwrap();
    let o = nerka(&["filter", "level >= WARN", s(&plain), a]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("plain.log has no time, so it can't share a view with"), "{}", err(&o));
    let json = d.join("j.json");
    std::fs::write(&json, "{\"level\": \"warn\"}\n").unwrap();
    let o = nerka(&["filter", "level >= WARN", s(&plain), s(&json)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("only files of one kind open as one view"), "{}", err(&o));
}

/// A text log whose lines start with times gets a time from the built-in
/// profile and interleaves with a DLT file by time (`--merge`); `--offset`
/// moves a file, `--profile` defines or forces how text is read.
#[test]
fn text_with_times_merges_with_dlt() {
    // In UTC, as the DLT's times: the text log's have no zone.
    let nerka = |a: &[&str]| nerka(&[&["--utc"][..], a].concat());
    let d = dir("profiles");
    let dlt = dlt_file(&d); // 2025-10-18 00:00:00 + 0..5 s
    let log = d.join("app.log");
    std::fs::write(
        &log,
        "2025-10-18 00:00:00.500 INFO app start\n\
         2025-10-18 00:00:02.500 ERROR app failed\n\
         \tcontinued\n\
         2025-10-18 00:00:04.500 WARN app retry\n",
    )
    .unwrap();
    let order = |o: &Output, words: &[&str]| {
        let text = out(o);
        let at: Vec<usize> = words.iter().map(|w| text.find(w).unwrap_or_else(|| panic!("{w} in {text}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{words:?} in order: {text}");
    };
    let o = nerka(&["--merge", "filter", "level >= WARN", s(&dlt), s(&log)]);
    assert!(o.status.success(), "{}", err(&o));
    order(&o, &["gps lost", "retry 1", "app failed", "link down", "gps weak", "app retry"]);
    assert!(!out(&o).contains("continued"), "a carried line keeps its own level (none)");
    // Moved by ten seconds: after every DLT message.
    let o = nerka(&["--merge", "--offset", "app.log=+10s", "filter", "proto == TEXT OR apid == COM", s(&dlt), s(&log)]);
    order(&o, &["retry 1", "link down", "link up", "app start", "app failed", "continued", "app retry"]);
    // `@time` on the text's lines.
    let o = nerka(&["filter", "-c", "@time >= \"2025-10-18 00:00:02\"", s(&log)]);
    assert_eq!(out(&o), "3\n", "{}", err(&o));
    // How each file's time is read.
    let o = nerka(&["--merge", "--offset", "trace.dlt=-1h", "open", s(&dlt), s(&log)]);
    assert!(
        out(&o).contains("time:        app.log: profile default (the default), the time each line starts with"),
        "{}",
        out(&o)
    );
    assert!(out(&o).contains("time:        trace.dlt: the file's own, moved -1h"), "{}", out(&o));
    // A profile without a time, forced: the text can't join the DLT.
    let o = nerka(&["--profile", "plain: time none", "--profile", "plain", "filter", "x", s(&log), s(&dlt)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("app.log has no time"), "{}", err(&o));
    // Defined without `name` or `first` it is forced at once, as it was
    // above in two steps (given both ways, still one).
    let o = nerka(&["--profile", "plain: time none", "filter", "x", s(&log), s(&dlt)]);
    assert!(err(&o).contains("app.log has no time"), "{}", err(&o));
    let o = nerka(&["--profile", "plain: time none", "--profile", "PLAIN", "filter", "-c", "raw ~ /app/", s(&log)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    // A profile chosen by its rules, with a signal of its own.
    let o = nerka(&[
        "--profile",
        "app: name app.*; time auto; signal word:enum=/app (?<word>\\w+)/",
        "filter",
        "@word == failed",
        s(&log),
    ]);
    assert_eq!(out(&o).lines().count(), 2, "{}{}", out(&o), err(&o));
    // `profile` is a field; a --signal of the name hides the profile's, said.
    let o = nerka(&["--merge", "filter", "-c", "profile == default", s(&dlt), s(&log)]);
    assert_eq!(out(&o), "4\n", "{}", err(&o));
    let o = nerka(&[
        "--signal",
        "word:enum=/(?<word>gps)/",
        "--profile",
        "app: name app.*; time auto; signal word:enum=/app (?<word>\\w+)/",
        "filter",
        "-c",
        "@word.event",
        s(&log),
    ]);
    assert!(err(&o).contains("@word of profile app isn't used: a signal of that name is given already"), "{}", err(&o));
    // Errors say what to write.
    let o = nerka(&["--profile", "nope", "filter", "x", s(&log)]);
    assert!(err(&o).contains("--profile nope: no such profile"), "{}", err(&o));
    let o = nerka(&["--profile", "a: when x", "filter", "x", s(&log)]);
    assert!(err(&o).contains("unknown clause 'when'"), "{}", err(&o));
    let o = nerka(&["--offset", "other.log=+1s", "filter", "x", s(&log)]);
    assert!(err(&o).contains("no file given is other.log"), "{}", err(&o));
    let o = nerka(&["--offset", "app.log", "filter", "x", s(&log)]);
    assert!(err(&o).contains("expected FILE=OFFSET"), "{}", err(&o));
}

/// Owner, 2026-11-15: a parameter given several times has several values;
/// each query using it is an instance per value, in every role.
#[test]
fn several_values_of_a_parameter_on_the_command_line() {
    let d = dir("instances");
    let pack = d.join("cam.nerka-pack");
    std::fs::write(&pack, "pack cam\nquery drops(cam)\n    /$cam drop/\nquery slow\n    /slow/\n").unwrap();
    let o = nerka(&[
        "--pack",
        s(&pack),
        "expand",
        "--parts",
        "--pick",
        "cam.slow",
        "-x",
        "cam.drops",
        "-p",
        "cam=CAM1",
        "-p",
        "cam=CAM 2, x",
    ]);
    assert_eq!(
        out(&o),
        "(/slow/) AND NOT (/CAM1 drop/) AND NOT (/CAM 2, x drop/)\n\
         include cam.slow: (/slow/)\n\
         exclude cam.drops(cam=CAM1): (/CAM1 drop/)\n\
         exclude cam.drops(cam=CAM 2, x): (/CAM 2, x drop/)\n"
    );
}

/// Patterns follow the saved configuration (`<config>/nerka/patterns`),
/// `--pattern-config`, `--set` and `--rule`; a mistake names its line.
#[test]
fn patterns_take_a_configuration() {
    let d = dir("patterns");
    let f = d.join("gear.log");
    std::fs::write(&f, "gear D\ngear P\ngear D\ngear N\ngear D\n").unwrap();
    let home = d.join("home");
    let run = |args: &[&str]| {
        let mut all = vec!["patterns"];
        all.extend_from_slice(args);
        all.push(s(&f));
        nerka_at(&home, &all)
    };
    let o = run(&[]);
    assert!(o.status.success() && out(&o).contains("gear {D|P|N}"), "{}{}", out(&o), err(&o));
    let o = run(&["--rule", "*: keep D"]);
    assert!(out(&o).contains("gear D") && !out(&o).contains("{D|"), "{}", out(&o));
    // Saved: used unless `--pattern-config -`.
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(home.join("nerka").join("patterns"), "# mine\nstate-values 2\n").unwrap();
    assert!(out(&run(&[])).contains("gear <*>"), "{}", out(&run(&[])));
    assert!(out(&run(&["--pattern-config", "-"])).contains("gear {D|P|N}"));
    assert!(out(&run(&["--set", "state-values=3"])).contains("gear {D|P|N}"));
    let o = run(&["--stats"]);
    assert!(err(&o).contains("stage 1: ") && err(&o).contains("kept apart:"), "{}", err(&o));
    std::fs::write(home.join("nerka").join("patterns"), "similarity 0.5\nsimlarity 0.4\n").unwrap();
    let o = run(&[]);
    assert!(!o.status.success() && err(&o).contains("line 2: unknown setting 'simlarity'"), "{}", err(&o));
    let o = run(&["--pattern-config", "-", "--rule", "apid NAV: keep x"]);
    assert!(!o.status.success() && err(&o).contains("isn't a rule"), "{}", err(&o));
}

/// `anonymize`: the words made up, the patterns the same.
#[test]
fn anonymize_keeps_the_patterns() {
    let d = dir("anonymize");
    let f = log_file(&d);
    let anon = d.join("anon.log");
    let o = nerka(&["anonymize", "-o", s(&anon), "--seed", "x", "--keep", "ERROR", s(&f)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(err(&o).contains("5 lines anonymized"), "{}", err(&o));
    let text = std::fs::read_to_string(&anon).unwrap();
    assert!(!text.contains("timeout") && text.contains("[ERROR]"), "{text}");
    let counts = |p: &Path| {
        let o = nerka(&["patterns", "--pattern-config", "-", "-n", "0", s(p)]);
        out(&o).lines().map(|l| l.split_whitespace().next().unwrap_or("").to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(counts(&f), counts(&anon));
    let o = nerka(&["anonymize", "-o", s(&f), s(&f)]);
    assert!(!o.status.success() && err(&o).contains("can't be one of the files read"));
}

// Review 2026-11-29 (correctness): an agent's `marks --add` on a line the
// user bookmarked keeps the user's note.
#[test]
fn marks_add_keeps_the_users_note() {
    let d = dir("marks-keep");
    let f = dlt_file(&d);
    assert!(nerka(&["marks", "--add", "2", "--note", "mine", "--by", "", s(&f)]).status.success());
    nerka(&["marks", "--add", "2", "--note", "the agent's", s(&f)]);
    let listed = out(&nerka(&["marks", "--json", s(&f)]));
    assert!(listed.contains("\"note\":\"mine\""), "the user's note is kept: {listed}");
}

// Review 2026-11-29 R8: a `--pack` path that isn't there is an error, not
// a library without it.
#[test]
fn a_pack_path_that_isnt_there_is_said() {
    let d = dir("pack-missing");
    let f = dlt_file(&d);
    let o = nerka(&["--pack", s(&d.join("nopack")), "filter", "-c", "raw ~ /x/", s(&f)]);
    assert_eq!(o.status.code(), Some(2));
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("--pack") && e.contains("nopack") && e.contains("no such file"), "{e}");
}

// Review 2026-11-29 R5: `bookmark` in a check, a lifecycle or a signal was
// accepted and never matched (they are worked out from the file, without
// the view's bookmarks): refused, saying so; a filter still finds them.
#[test]
fn bookmark_in_a_check_lifecycle_or_signal_is_refused() {
    let d = dir("check-bookmark");
    let f = dlt_file(&d);
    assert!(nerka(&["marks", "--add", "2", "--note", "x", s(&f)]).status.success());
    assert_eq!(out(&nerka(&["filter", "-c", "bookmark", s(&f)])).trim(), "1");
    for args in [
        &["--check", "b: lines bookmark; exists", "check"][..],
        &["--lifecycle", "b: lines bookmark; reset uptime", "lifecycles"][..],
        &["--signal", "b=bookmark AND /(?<b>\\d+)/", "filter", "-c", "@b > 0"][..],
    ] {
        let o = nerka(&[args, &[s(&f)]].concat());
        let e = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {e}");
        assert!(e.contains("'bookmark' can't be used here, only in a filter"), "{args:?}: {e}");
    }
}

/// Review 2026-12-19 (parity): a library query's `signals:` value is a
/// signal in the window; picked on the command line it is unknown.
#[test]
fn a_picked_querys_signal_is_usable_in_q() {
    let d = dir("pick-signals");
    let f = dlt_file(&d);
    let pack = d.join("p.nerka-pack");
    std::fs::write(
        &pack,
        "pack p\nquery down  signals: active:value(1)\n    payload ~ /link down/\nquery up  signals: active:value(0)\n    payload ~ /link up/\n",
    )
    .unwrap();
    let o =
        nerka(&["--pack", s(&pack), "search", "--pick", "p.down", "--pick", "p.up", "-q", "@active == 1", "-c", s(&f)]);
    assert!(!err(&o).contains("unknown signal"), "{}", err(&o));
    // `link down` sets 1 (rows 4, 5), `link up` 0: one hit, down's.
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "1\np.down\t1\np.up\t0\n"), "{}", err(&o));
}

/// Review 2026-12-19 (architecture): signals.md, ai.md: an agent's signal
/// loses to any other source's, as in the window.
#[test]
fn a_profiles_signal_wins_over_an_agents() {
    let d = dir("agent-vs-profile");
    let f = std::path::absolute(d.join("sig.log")).unwrap();
    std::fs::write(&f, "a=1 b=100\na=2 b=200\n").unwrap();
    let home = d.join("home");
    std::fs::create_dir_all(home.join("nerka")).unwrap();
    std::fs::write(home.join("nerka/agent-signals"), format!("n=/a=(?<n>\\d+)/\t{}\n", f.display())).unwrap();
    let o = nerka_at(&home, &["--profile", "p: time none; signal n=/b=(?<n>\\d+)/", "filter", "-c", "@n > 50", s(&f)]);
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), "2\n"), "{}", err(&o));
}
