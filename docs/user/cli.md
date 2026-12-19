---
title: "The command line"
description: "The nerka command line: filter, search, open, lines, check, lifecycles, patterns, compare, anonymize, export and import, with every option for DLT, pcap, MF4, JSON and text logs."
---

# The command line

```
nerka [OPTIONS] <COMMAND>
```

`nerka help <command>` (or `nerka <command> --help`) lists every option.
Options for opening files (below) go before or after the command.
`nerka help nfd` prints the [query language](queries.md)'s grammar with
examples; `nerka help fields FILE…` the fields queries can use on those
files.

## Commands

| Command | Does |
|---|---|
| `open FILE…` | index the file(s) and print lines, size, throughput, fields, protocols and what was skipped |
| `mcp` | an [MCP](agents.md#with-you-on-your-window-mcp) server for an AI agent, working on a nerka window's tabs; `--install CLIENT`, `--config`, `--window PID` |
| `help [TOPIC]` | the commands, a command's options, `nfd` (the query language), `fields FILE…`, `agent` (how to analyse with nerka, for [AI agents](agents.md)) or `skill` (the same as a `SKILL.md`) |
| `filter QUERY FILE…` | print the lines an [NFD query](queries.md) keeps |
| `search PATTERN FILE…` | print the lines a regex matches, like `grep -n` |
| `lines FILE FROM TO` | print a range of lines (1-based, inclusive), each with its number (`-N`: without) |
| `marks FILE` | list the bookmarks saved for a file; `--add LINE --note TEXT` adds one (an [agent's](agents.md) finding), `--remove LINE` removes one |
| `expand` | turn [Library](library.md) picks into plain NFD |
| `packs` | list the loaded packs and their queries |
| `check FILE…` | run the [checks](checks.md) (your saved ones that are on, and `--check`): issues and facts |
| `lifecycles FILE…` | print the [lifecycles](lifecycles.md) (your saved ones, and `--lifecycle`) and their findings |
| `summary FILE…` | [one report](#summary): what the file is, its lifecycles run by run and its checks' results, with a [preset's](library.md#presets) lines (`--preset`) |
| `patterns FILE…` | group lines into message patterns (experimental), each with its count and a query |
| `compare A B` | what differs between two files, or two filters' lines (experimental): patterns and values new, gone, more or less often |
| `anonymize -o OUT FILE…` | the lines with every word made up, to share a trace: same structure, same patterns |
| `export` | write your setup as a [settings bundle](bundles.md) |
| `import FILE` | read a settings bundle into your setup |

```
nerka filter 'level >= ERROR AND raw ~ /SSL|CERT/i' app.log
nerka filter 'apid == NAV AND level >= WARN' trace.dlt
nerka search -i 'timeout|refused' app.log
nerka search --in 'level >= WARN' -c timeout app.log     # only among a filter's lines
nerka open trace.pcap
nerka lines app.log 100 120
cat app.log | nerka filter 'level >= WARN' -     # text from stdin
```

A file named `-` is text read from stdin (DLT and captures need a file).

## Output

Lines print with their number (`1234:…`); `-N` leaves it out. With several
files, each line prints as `FILE:LINE:` with the file's own line number.
`-c` prints only the count. `--stats` prints timing to stderr.

### For scripts and agents

`--json` prints JSON instead, one compact object per line (JSON Lines) for
commands that print lines, and one object for the others:

| Command | `--json` prints |
|---|---|
| `filter`, `search`, `lines` | a line each: `{"file", "line", "time", "level", "raw"}`; `filter --before / --after` adds `"match"` (false: a line around a match), pack picks add `"queries"` |
| `filter -c`, `search -c` | `{"count": N}` (pack picks: and `"queries": {"pack.q": N}`) |
| `open` | the files, format, size, lines, index, columns, fields (`name`, `kind`, `costly`), protocols, first and last time, lines per level, how each file was read, notes, and `defined`: the signals, lifecycles and checks a command here uses (`name`, `spec`, `on`, `from`: `saved` or `given`) |
| `marks` | a bookmark each: `{"file", "line", "name", "note", "author", "unsure", "raw"}` (`author`: `ai`, or null for yours) |
| `patterns` | `{"total", "patterns": […], "more"}`, each pattern with what `--values`, `--queries`, `--lines` add |
| `compare` | `{"a", "b", "min_score", "show", "rows", "differences": […], "more"}`; a difference's `change` is `new`, `gone`, `changed` or `same` |
| `check`, `lifecycles` | [their results](checks.md) |
| `summary` | `{"files", "format", "lines", "time", "levels", "preset", "lifecycles", "checks", "issues"}`: each lifecycle's `runs` (with `preset_lines` and the checks' `issues` in each) and `findings`; the checks' rows as `check --json` gives them, overall and where a run found something |

- `line` counts from 1, in the line's own file (a record: its first line;
  `"lines"`: how many it holds; with a query, `"match_line"`: its first
  line that matched, and `"matches"`: how many did); `time` is UTC in RFC 3339
  (`2026-11-07T10:00:02.000000Z`) whatever `--local-time` says, a time of
  day as `10:00:02.000000`; `time` and `level` are `null` on a line
  without one.
- `--fields apid,ctid` adds `"fields": {"apid": "NAV", "ctid": "MAIN"}`,
  typed (text as strings, numbers as numbers); an unknown field is an
  error listing the file's fields.
- `--width N` cuts each line's `raw` at N characters, with `…`, and says
  its length as `"raw_chars"` (a DLT payload of hex can run to thousands
  of characters); without `--json` it cuts the printed lines.

Big results come in pages:

| Option | |
|---|---|
| `-m, --max-count N` | print at most N lines; how many more there are goes to stderr (`nerka: 120 more lines: --skip 20 for the next`), with `--json` as a last line `{"more": 120, "skip": 20}` |
| `--skip N` | leave out the first N lines: with `-m`, the next page |

`-c` counts every line whatever `-m` and `--skip` say, so a script (or an
agent) can ask how big a result is before reading it. Lines around a
condition come by time: `filter --before / --after`, or
[`before` / `after` / `around`](queries.md#around-a-condition-by-time) in
a query.

```
nerka filter -c 'level >= ERROR' trace.dlt
nerka filter --json -m 50 --fields apid,ctid 'level >= ERROR' trace.dlt
nerka filter --json -m 50 --skip 50 'level >= ERROR' trace.dlt
nerka open --json trace.dlt
```

Warnings go to stderr: a query value no line can have (`proto == FOO` in a
capture without it, a `file` no file is), what a reader skipped, a check
whose lines' times go backward.

## `filter` and `search`

| Option | |
|---|---|
| `-c, --count` | only the number of lines (with pack picks, the hits per query too) |
| `-N, --no-line-numbers` | no line numbers |
| `--stats` | timing on stderr |
| `search -i`, `-F`, `-v` | ignore case, a literal pattern, the lines that don't match |
| `search -q, --query NFD` (or `--in`) | search only among the lines an NFD filter keeps |
| `filter --before DUR`, `--after DUR` | also every line within that time before / after each match (`30s`, `500ms`, `2m`), the matches marked `>`, `--` between windows apart: what led to an error, for a person or an agent ([around a condition](queries.md#around-a-condition-by-time)) |

Instead of a pattern, `search` and `expand` take **pack picks**, and
`search` then prints which query matched each line. The picked queries'
named groups and `signals:` values are signals in `-q`, as in a tab
(`--pick eng.started --pick eng.stopped -q '@active == 1'`):

| Option | |
|---|---|
| `--pick ID` | include a query (`pack.query`) |
| `-l, --pick-label LABEL` (or `--label`) | include every query with this label (or one below it) |
| `--require ID`, `-R, --require-label LABEL` | lines must match it too (AND) |
| `-x, --exclude ID`, `-X, --exclude-label LABEL` | leave out what it matches (AND NOT) |
| `-p, --param NAME=VALUE` | a parameter's value, escaped where it's used |
| `--raw-param NAME=VALUE` | a parameter's value as regex syntax inside regexes |
| `expand --parts` | also each picked query's part of the expansion |

The picks, and `--pack`, `--fibex`, `--signal`, `--lifecycle` and
`--check`, are spelled and read the same in [`nerka-gui`](gui.md#command-line-options).

```
nerka --pack examples/packs/ expand -l ota -p cam=CAM1 --parts
nerka --pack examples/packs/ search --in 'level >= WARN' -l ota -p cam=CAM1 app.log
nerka filter --before 30s --after 2s 'payload ~ /watchdog reset/' trace.dlt
```

## `marks`

| Option | |
|---|---|
| `--add LINE` | bookmark the line (from 1), or change the bookmark there; prints it |
| `--note TEXT`, `--name NAME` | with `--add`: its note, its name (default: the first free of `B1`, `B2`…) |
| `--by WHO` | with `--add`: who made it; a new one is `ai`'s by default, `--by ''` makes it yours; a line you bookmarked can only be changed with `--by ''` |
| `--remove LINE` | remove the bookmark on the line |
| `--json` | JSON Lines |

```
nerka marks --add 1234 --note 'first watchdog reset' trace.dlt
nerka marks trace.dlt
```

## `check` and `lifecycles`

| Option | |
|---|---|
| `-n, --name NAME` | only this check (on or off) / lifecycle |
| `--json` | JSON output |
| `--strict` | exit status 1 when an issue (or a finding) shows up |
| `check -e, --evidence N` | print up to N places per result, with their lines |
| `lifecycles --count QUERY` | count a query's lines per lifecycle |

## `summary`

```
nerka summary trace.dlt
nerka summary --preset 'cam triage' -e 2 trace.dlt
nerka summary --json --strict trace.dlt
```

One report of a file (or several as one view): what it is (format, lines,
time span, lines per level), each lifecycle's runs (start, end, duration,
how it ended, its lines, the issues checks found in it) and its findings,
and each check's result overall and in the runs where it found something,
with evidence. The lifecycles and checks are your saved ones and the
command line's (`--lifecycle`, `--check`), as for `lifecycles` and `check`.

| Option | |
|---|---|
| `--preset NAME\|FILE` | a [preset](library.md#presets) (saved, by name, or a `.nerka-preset` file): how many lines its filter keeps (its Filter box as saved; empty: every line), overall and per run (the lines from a run's start to the next one's), the signals its queries give, for the checks, and the checks, lifecycles and signals it names: those run (a saved one switched off too), the others don't (a `--check`, `--lifecycle` or `--signal` still does) |
| `-e, --evidence N` | places per check result, with their lines (default 1) |
| `--json` | JSON output |
| `--strict` | exit status 1 when a check finds an issue |

## `patterns` (experimental)

`patterns` groups lines by the message they print, whatever values they
carry, and keeps the values. `connection established peer=10.0.3.7` and
`… peer=10.0.9.12` are one pattern, `connection established peer=<*>`;
`gear=D`, `gear=P` and `gear=N` are one, `gear={D|P|N}`: a part with a few
values that repeat is a **state**, shown with its values (most lines
first), while a part with many (users, addresses, numbers) shows as `<*>`.

How (in full: [How patterns work](patterns.md)): values holding a digit (numbers, hex, times, addresses) are masked
first; messages of the same length, first word and fields (DLT `apid`,
`ctid`, …) that are alike enough join a template, the words where they
differ becoming slots; a message differing from a template in two words or
more starts a template of its own. Words most messages share at the same
place from their start or end whatever their length, a header or footer
such as `LOG:` … `Elapsed[us]: 412; #3`, don't count as alike: two short
messages between them are two patterns (a field's values with only a few
lines here and there are sampled across the whole file for this). Then templates are aligned atom by atom (words and
single characters), so a varying part can also sit inside a word
(`gear=D`), come first (`{RUNNING|IDLE} state entered`) or have different
lengths (`thermal throttling {engaged at <*> C|released}`, `job done
{∅|fast}`, `∅`: nothing there). Two templates join when they share enough
words and differ, at each place, by one word at most on one side, and in
one new place at most. Two slots made at once would always change together:
`warning the data was read` and `status the data is read` stay two
patterns. Once `warning the data is read` turns up, the two places are seen
to vary on their own, and all three join as `{warning|status} the data
{was|is} read`. Last, a pattern whose lines another's query takes too (a
message split by the shape of a value, `proxy.lab.example.edu:<*> open
through proxy …` beside `<*> open through proxy …`) joins that one,
however few words they share.

A DLT message's `payload` is grouped (other files: the line), and fields
such as `apid` that tell the patterns apart print with them. The file
isn't one of them: files read together are one set of lines. Each pattern
prints its count, its share, its first line and the template, most lines
first.

| Option | |
|---|---|
| `-q, --query NFD` (or `--in`) | only the lines an NFD filter keeps |
| `--rare` | the rarest patterns first: the odd message out |
| `--values` | also each slot's values: lines, first and last line (read from the lines themselves where two of a message's templates differed; `(not read)`: lines whose value couldn't be read, never compared) |
| `--queries` | also each pattern's NFD query, to `filter` its lines |
| `-l, --lines N` | also each pattern's first N lines with their numbers (`0`: all) |
| `-n, --top N` | print at most N patterns (default 30; `0`: all) |
| `--field NAME` | group this field's text (`raw`: the line) |
| `--pattern-config FILE` | settings and rules (below; default: the saved ones, `-`: none) |
| `--set KEY=VALUE` | a setting for this run, e.g. `similarity=0.7` (repeatable) |
| `--rule RULE` | a rule for this run, e.g. `'apid == NAV: keep Elapsed'` (repeatable) |
| `--similarity S` | the setting `similarity` (0–1, default 0.5): how alike a message must be to join a template |
| `--no-merge` | the setting `merge off`: don't align templates (only messages of the same length join) |
| `--stats` | timing on stderr, and what each stage did: templates, and those kept apart and why |

```
nerka patterns app.log
nerka patterns --values --in 'apid == NAV' trace.dlt
nerka patterns --rare --in 'level >= WARN' --queries trace.dlt
nerka patterns -n 5 --lines 3 app.log
nerka patterns --rule 'apid == PWR: apart voltage= undervoltage' --set new-slots=2 trace.dlt
```

Non-verbose DLT messages without a [FIBEX](formats.md) have no text,
only their id and bytes (`[1001] 0a ff 3c …`): they are grouped by their
message id (`mid`, shown with the pattern), the bytes one value, so each
message is a pattern (`mid=1001 [<*>] <*>`). With a FIBEX they are text
like any other. Lines that hardly repeat (a binary file read as
text) don't each become a pattern: past a few thousand, the rest of a
length go into one, marked *not sorted*. Messages longer than 64 words are
grouped by their first 63, the rest shown as `…`.

### The pattern configuration

How lines group can be tuned without a new nerka: one file,
`%APPDATA%\nerka\patterns` (Linux `~/.config/nerka/patterns`), read by
`patterns` and `compare`, holds settings and rules, a line each, `#` to the
end of a line a comment. A mistake (an unknown setting, a bad regex) stops
with its line number. It is part of [settings bundles](bundles.md), so a
tester's configuration can be sent with a bug report. `--set` and `--rule`
come after the file's lines, `--similarity` and `--no-merge` last.

```
# Settings (these are the defaults)
similarity 0.5            # stage 1: share of words alike to join a template
new-wildcards 1           # stage 1: words a message may turn into wildcards at once
new-slots 1               # stage 2: slots one merge may make
side 4                    # stage 2: tokens on the longer side of a slot
state-values 16           # a slot with more values (2–16) is <*>, not a state
header sample 32 min 8 share 0.5 places 3   # header/footer detection
merge on                  # stage 2 at all
lone-word on              # a message's only word is never a slot

# Rules: SCOPE: ACTION
apid == NAV: keep Elapsed
ecu == ECU1 AND apid == GPS*: max-slots 2
*: value /[a-z][\w-]*(\.[a-z][\w-]*)+/
apid == PWR: apart voltage= undervoltage
ctid == TCP: no-merge
*: header INFO: WARN: ERROR:
*: ignore /heartbeat/
ctid == TCP: set similarity 0.7
*: prefix /\[[^\]]*\] \[(?<uart>\w+):\w+\] /
```

The header settings: lines of a context held back per chunk (`sample`),
the fewest to detect a header or footer on (`min`), the share of them a
word must be on, more than (`share`), and how many tokens from the start
and the end it may be at (`places`).

`lone-word`: a message's only word is never a slot. A level near the
start of a text line (`INFO`, `587~DEBUG`) counts as header, and two
messages whose words in common are only header and footer stay two
patterns: `[ 2088.35]~DLT~ 587~INFO ~dlt_message_init()` and `…
~dlt_message_free()`, or `LOG: radar: OK` and `LOG: imu: OFFLINE`. A
state still needs a word of the message in common (`door {open|closed}`).
`lone-word off` joins them, the word in a slot: fewer patterns.

A rule's **scope** is the fields lines are grouped by: for DLT `ecu`,
`apid`, `ctid`, `type`, `mode`, `proto` (the short text fields), for a
text file `profile` (the [profile](formats.md#profiles) it is read with:
`profile == sail_log` keeps a rule to those files) and its profile's text
fields; `FIELD == VALUE`, `*` in a value for any text,
`"…"` for a value with spaces, joined by `AND`; `*` alone is every line. A
field a file doesn't have is empty there.

| Action | Effect |
|---|---|
| `keep WORD…` | the word is never in a slot: a message differing there is a pattern of its own (`keep undervoltage`: `undervoltage <*> mV` apart from `voltage=<*> mV`) |
| `value /REGEX/` | text a token holds that the regex finds is a value (`<*>`), as a digit makes one: host names |
| `literal /REGEX/` | text the regex finds is never a value, though it holds a digit (`ECU1`, `v2`) |
| `max-slots N` | a pattern has N slots at most; a merge making more is refused |
| `apart WORD WORD…` | words (or parts like `voltage=`) never in one slot together |
| `header WORD…` | header or footer tokens, passed over whatever the detection says |
| `no-merge` | templates aren't aligned (stage 1 only) |
| `ignore`, `ignore /REGEX/` | the lines (whose message the regex finds) are left out, of `compare` too |
| `set SETTING` | a setting for these lines only: `set similarity 0.7` |
| `prefix /REGEX/` | what the regex matches at the start of a message isn't the message: a time and a source before each line (`[00:01:02.345] [uart2:MODEM] battery 37%`). Its named groups (`(?<uart>…)`) are fields of the line: shown with the pattern, usable in a later rule's scope (`uart == uart0: ignore`), and lines of different values never share a pattern. Without names nothing is kept apart. A line the regex doesn't match stays whole, in patterns of its own |

Rules are read top to bottom. Of those setting one thing (`max-slots`,
`no-merge`, `prefix`, each setting of `set`) the first that applies counts;
the others add up (two `keep` rules keep both words).

A `prefix` rule's scope is the file's own fields (its groups come from it).
A pattern's query puts the regex back before the message, each group's
value written in: `raw ~ /^(?:\[[^\]]*\] \[(?:uart2):\w+\] )\s*battery…/`.
A group named like a field of the file is left out (the field counts).

## `compare` (experimental)

`compare` groups two sets of lines into patterns together, so a pattern is
the same on both sides, then lists what differs, in three parts (a fourth
on request):

- **New in B**: patterns, and values of a pattern's slots, that only B has;
- **Gone from B**: those only A has;
- **Changed**: those in both, more or less often (a pattern against all of
  its side's lines, a value against its pattern's), surest first;
- **Same** (`--show same`, or `all`): those in both whose change scores
  less than `--min-score`, most lines first: what both sets do alike, to
  confirm the same behaviour on both sides.

So a value stands out even inside a pattern it was merged into:
`undervoltage` new in B, while `{voltage=|undervoltage} <*> mV` holds
steady. The score is a log-likelihood ratio (G²): it weighs the evidence,
so 1 line against none scores low and 500 against none high; `--min-score`
tells a change from the same, new and gone ones are listed whatever their
score. `--rows patterns` leaves the values out (the patterns only),
`--rows values` lists the values only. Each line
prints the score, the lines in A and B, the change (`new`, `gone`, `×2.08`:
how many times as often, by share), and the first line on the side it's on
or grew on (`B:6412`).

The sets are two files, or one file's lines of two filters, e.g. two
[lifecycles](lifecycles.md):

```
nerka compare good.dlt bad.dlt
nerka compare --in 'apid == NAV' good.dlt bad.dlt
nerka compare --show same --rows patterns good.dlt bad.dlt
nerka --lifecycle 'ecu1: lines ecu == ECU1; reset uptime; planned payload ~ /shutdown/' compare --a '@ecu1 == 1' --b '@ecu1 == 2' trace.dlt
```

| Option | |
|---|---|
| `--a FILTER`, `--b FILTER` | set A's, set B's lines: only those an NFD filter keeps (one file: both needed) |
| `-q, --query NFD` (or `--in`) | both sets: only the lines an NFD filter keeps |
| `--min-score S` | a change at least this sure is *changed*, a less sure one *same* (default 10.8, p = 0.001; 3.84 is p = 0.05) |
| `--show LIST` | what to list, comma-separated: `new`, `gone`, `changed`, `same`, or `all` (default `new,gone,changed`) |
| `--rows ROWS` | `all` (default), `patterns` (no slot values) or `values` (slot values only) |
| `-n, --top N` | print at most N differences (default 30; `0`: all) |
| `--queries` | also each pattern's NFD query |
| `--field NAME`, `--pattern-config FILE`, `--set`, `--rule`, `--similarity S`, `--no-merge` | as for `patterns` |
| `--stats` | timing on stderr |

## `anonymize`

`anonymize` writes the files' lines with every word replaced by a
made-up one, so a trace can be shared (to tune patterns, with a bug
report) without what it says. A word becomes letters of the same length
and case, the same everywhere and never another word's, so messages keep
their structure and the same [patterns](#patterns-experimental) with the
same counts; a run holding a digit keeps its digits as digits (made up per
run); spaces and punctuation stay, and so do level names in upper case
(`INFO`, `ERROR`: the levels read from the text). A DLT file stays DLT: times, levels and
the ECU, application and context IDs are kept (`--ids`: made up too), the
payload is written as one string. Other files become text.

The words are keyed at random each time, so nobody can map them back;
`--seed` makes the same words every time (two files anonymized alike).

| Option | |
|---|---|
| `-o, --output OUT` | the file to write (not one of those read) |
| `-q, --query NFD` (or `--in`) | only the lines an NFD filter keeps |
| `--keep WORD` | a word left as it is (repeatable, any case): `LOG:`, `Elapsed` |
| `--seed TEXT` | the same seed, the same words |
| `--ids` | make up DLT IDs too |

```
nerka anonymize -o shared.dlt trace.dlt
nerka anonymize -o shared.log --keep ERROR --keep WARN --in 'level >= WARN' app.log
```

## `export` and `import`

| Option | |
|---|---|
| `export -o, --output FILE` | the bundle file (default: stdout) |
| `export --only KIND[:NAME]` | only these items (`packs`, `check:storm`; repeatable) |
| `import --dry-run` | only print what would happen |
| `import --conflicts both\|theirs\|mine` | an item that differs from yours: keep both (default), take theirs, keep yours |

## Options for opening files

These apply to every command:

| Option | |
|---|---|
| `--merge` | several files: their lines sorted by time (files that know their times: DLT, captures, text with a time; ties in the order given); else one after another, in the order they start when every file knows its times, else in the order given. Without it: as your viewer's tabs last did (**Sort by time**) |
| `--keep-order` | several files one after another, not merged, whatever your viewer's tabs last did |
| `--records SPEC` | read text as records: `start=/REGEX/`, `blank`, `sep=/REGEX/`, `json`, `lines` or `auto` ([Files and formats](formats.md)) |
| `--profile NAME` | read every text file with this [profile](formats.md#profiles) (a saved one, or `default`) |
| `--profile 'NAME: CLAUSES'` | define a profile for the run, chosen by its rules before the saved ones (repeatable); one with neither `name` nor `first` is forced on every text file, as `--profile NAME` would |
| `--offset FILE=OFFSET` | move a file's times (`trace.dlt=+3h`, `app.log=-0.250s`; the file as given or its name; repeatable) |
| `--dlt-port PORT`, `--someip-port PORT`, `--syslog-port PORT` | ports of these protocols in captures: UDP destination and TCP server ports (repeatable; defaults 3490, 30490, 514; syslog: UDP only) |
| `--protocol FILE` | a [protocol definition](protocol-definitions.md) (`.ksy`) |
| `--protocol-port NAME=PORT` | a protocol's port (short for `--route NAME:PORT`) |
| `--route NAME:RULE` | which datagrams are a protocol's: a port or range, or conditions (`DLT:port=3490,src=10.0.0.0/8`, `DOIP:tcp=13400`, `GPTP:eth=0x88F7`; `LLCP:eth=llc,sap=0x42`; keys `port`, `udp`, `tcp`, `eth`, `sap`, `sport`, `src`, `dst`, `vlan`, `transport`) |
| `--disable-protocol NAME` | don't read this protocol in captures |
| `--fibex FILE` | FIBEX file for DLT non-verbose messages |
| `--unpack-dir DIR` | where compressed MF4 data is unpacked (default: the per-user cache) |
| `--local-time` | show and read times in this computer's zone (default: as your viewer shows them, Settings → Times; nothing saved: local, as the viewer) |
| `--utc` | show and read times in UTC, whatever your viewer shows |
| `--mf4-utc` | read an MF4 start time marked as local time as UTC |
| `--pack DIR\|FILE` | load query packs besides your own |
| `--signal SPEC` | define a [signal](signals.md) (one named like a saved signal replaces it) |
| `--lifecycle SPEC` | define a [lifecycle](lifecycles.md) (likewise) |
| `--check SPEC` | define a [check](checks.md) (likewise) |
| `--no-saved` | leave out what is [saved](#what-you-saved): only the command line counts |

## What you saved

Every command uses what you saved in nerka-gui, as a window does, so the
command line (and an [agent](agents.md) using it) finds what you find:

- your packs, your signals and lifecycles and your checks (those switched
  on), [profiles](formats.md#profiles) and the
  [pattern configuration](#the-pattern-configuration);
- how captures are read (Settings → Captures: the protocols' ports and
  rules, protocols turned off, the protocol definitions loaded there), the
  MF4 time setting, the unpack cache's limit, and the FIBEX files of
  **Load at start**;
- local time or UTC (Settings → Times → Show), and whether several files
  are merged by time (a tab's **Sort by time**, the last choice); JSON's
  `time` is UTC either way, while a DLT line's `raw` is its text as shown;
- what a file's **Records…** and **Files** windows chose for it: how it is
  split into records, a profile forced on it, its offset;
- the signals an [agent](agents.md) defined on a file in your window.

An option given on the command line wins over what is saved for the same
thing: `--dlt-port` over the saved DLT ports, a `--route` over that
protocol's saved rules (and it reads a protocol saved as off), `--records`,
`--profile` and `--offset` over what a file's windows chose, `--fibex`
over **Load at start**, `--utc` / `--local-time` and `--merge` /
`--keep-order` over the viewer's choices, and a `--signal`, `--lifecycle` or `--check` over
the saved one of its name. `nerka open` lists the signals, lifecycles and
checks a command uses (`from`: `saved`, `agent` or `given`); a saved item
that can't be read, or can't run on the file (a lifecycle using a field
it lacks, a check `per` a lifecycle that's gone), is named on stderr and
left out; named with `-n`, it is an error. `--no-saved` leaves all of it
out, for a run that depends on its command line only (a script, a bug
report); add `--utc` for times that don't depend on the computer's zone
either.

## Exit status

As grep's:

- **0:** lines found (`filter`, `search`), or done.
- **1:** nothing found: `filter` and `search` with no line (with `-c`,
  after printing `0`); also `check --strict` finding an issue,
  `lifecycles --strict` a finding, and `import` meeting an invalid item
  (the others are still imported).
- **2:** an error, printed as `nerka: …` on stderr: a query that doesn't
  parse, a file that can't be read, a usage error (an unknown option, a
  missing argument).
