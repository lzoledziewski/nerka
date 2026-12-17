---
title: "Queries (NFD)"
description: "NFD, nerka's filter language: fields, operators, regexes, log levels, signals and bookmarks, and how the search boxes read plain words."
---

# Queries (NFD)

**NFD** is nerka's filter language. The same query works in the GUI's boxes,
in `nerka filter`, in query packs, signals, lifecycles and checks.

```
level >= ERROR AND raw ~ /SSL|CERT/i AND NOT raw ~ /healthcheck/
apid == NAV AND level >= WARN AND payload ~ "timeout"
@speed > 100 OR bookmark
```

## Conditions

| Write | Holds when |
|---|---|
| `FIELD OP VALUE` | the line's field compares so: `level >= WARN`, `apid == NAV`, `mcnt < 10` |
| `/regex/`, `/regex/i` | the whole line (`raw`) matches the regex (`i`: ignore case) |
| `"text"` | the whole line contains the text |
| `@signal OP VALUE` | a [signal](signals.md)'s value compares so |
| `bookmark` | the line has a bookmark |
| `outside` | text read as [records](formats.md#multi-line-records): a row outside every record (`NOT outside`: the records only) |
| `A AND B`, `A OR B`, `NOT A`, `( … )` | logic; also `&&`, `\|\|`, `!` |

**Operators:** `==`, `!=`, `>=`, `<=`, `>`, `<`, and `~` / `!~` (matches /
doesn't match a regex, or contains / doesn't contain a quoted text).

**Values:** a word (`NAV`, `42`, `0x2a`), a quoted string (`"two words"`,
with `\"` and `\\`) or a regex (`/re/`, `/re/i`). Keywords and field names
ignore case; values don't (except `proto`).

**A line without the field** satisfies only `!=` and `!~`.

## Fields

| Source | Fields |
|---|---|
| Every line | `raw` (the line as its file shows it alone: a text line as it is, a DLT row its columns joined by tabs; the same in a view of several files, [formats](formats.md#several-files-as-one-view)), `level` (compares by severity: `TRACE < DEBUG < INFO < NOTICE < WARN < ERROR < FATAL`), `bookmark` |
| DLT | `ecu apid ctid type mcnt tmsp seid mid mode payload` |
| SOME/IP | `service method client session iface type rc len payload`; service discovery: `sd` (its entries, as in `payload`), `sd.reboot` |
| syslog | `facility host app pid msgid stamp payload` |
| A protocol definition | its own ([Protocol definitions](protocol-definitions.md)) |
| Captures | `proto` (the protocol's name; `==` ignores case), and where a datagram or TCP segment came from: `net.src`, `net.dst` (addresses), `net.sport`, `net.port` (ports), `net.vlan`, `net.transport` (`UDP`, `TCP`, `ETH`, `LLC` for 802.3), `net.stream` (a TCP connection's number), `net.ethertype` (an Ethernet frame's that isn't IP; an 802.3 frame's length), `net.sap` (an 802.3 frame's DSAP) |
| Text and JSON | `profile`: the [profile](formats.md#profiles) the file is read with (`profile == app`, `profile == default`) |
| JSON records | their keys (`ctx.user`, `latency`) |
| Several files | `file` (below) |

**Kinds:** text fields take `==`, `!=`, `~`, `!~`; numbers take every
comparison, and `~` / `!~` on their decimal text; a number with a fraction
(`temp > 20.5`) comes from JSON. A field like DLT's `payload` decodes the
message, so nerka checks it after the cheap conditions.

**Names that clash:** nerka's own fields can also be written `nfd.raw`,
`nfd.level`, `nfd.bookmark`; a JSON key named like one of them, or
`profile`, is `json.raw`, `json.profile`. In a view of several protocols, a field two protocols give
different kinds is written with the protocol's name: `dlt.type`,
`sens.type` (a plain `type` says which to write).

**Levels in text** are recognised from a whole upper-case word in a line's
first 160 bytes: `ERROR`, `[WARN]`, `level=INFO`, also `WARNING`, `ERR`,
`CRIT`. DLT, syslog, SOME/IP and protocol definitions bring their own
levels; JSON takes a `level`, `severity`, `lvl` or `loglevel` key (any case,
or a number: 30 info, 40 warn, 50 error).

## `file` in a view of several files

`file` is the file's name, or the end of its path that tells two files of
one name apart:

```
file == trace.dlt
file == "ecu1/trace.dlt"        # quoted: a / would start a regex
file ~ /ecu1/
```

A `file` value no file has is warned about, with what to write instead;
so is a `profile` no file here is read with.

## Signals and bookmarks

```
@speed > 100                 # the signal's state: the value it holds on the line
@gear.event == D             # a line that carries the value
@gear.changed                # a line where the value changed
@time >= "2025-10-18 10:00:00"
@ecu1 == 2                   # the line is in ECU1's second lifecycle
@ecu1.elapsed <= 12s         # in the first 12 s of one of ECU1's lifecycles
@ota.elapsed > 60s           # @ota's value unchanged for over a minute
bookmark == B2               # the bookmark's name
bookmark ~ /fan/             # its name or note
```

`bookmark` is for filters and searches: a [check](checks.md),
[lifecycle](lifecycles.md) or [signal](signals.md) is worked out from the
file, not from a view's bookmarks, and refuses it.

`@name` is a signal of the tab or command ([Signals](signals.md)); an
unknown one is an error. `@time` is the line's time where the file knows it
(DLT, captures): compare it with a quoted date-time, or a time of day
(`"10:00:00"`). `@line` is the line's number in its own file, in a tab of
several files too: `@line < 526`, `file == b.log AND @line >= 190`.

## Around a condition, by time

```
before(30s, payload ~ /crash/)              # up to 30 s before a crash line (and the line)
after(2s, level >= ERROR)                   # up to 2 s after an error
around(30s, 5s, {sys.fault}) AND ecu == ECU1
before(1m, /watchdog/) AND NOT /watchdog/   # what led to it, without it
window(-10s, -5s, bookmark == B3)           # from 10 s to 5 s before bookmark B3
window(5s, 10s, bookmark == B3)             # from 5 s to 10 s after it
```

A line is kept when its time lies within the window before (`before`),
after (`after`), around (`around`, before then after) or between two
offsets from (`window`) a line the inner query keeps; windows that overlap join. The inner query is any query,
another window too, and runs once over the file before the search. A line
without a time is in no window; on a file without times it's an error.
Durations: `500ms`, `30s` (or `30`), `2m`, `1h`.

`window(FROM, TO, X)` names the window by its two ends, offsets from the
line, before it negative: `window(-10s, -5s, X)` runs from 10 s before to
5 s before it, without the line itself; `window(-30s, 0, X)` is
`before(30s, X)`, `window(0, 2s, X)` is `after(2s, X)`. `around` says the
same with a length before and a length after, either negative:
`around(10s, -5s, X)` is `window(-10s, -5s, X)`. Slices like that compare
well: in the Patterns window's **⚖ Compare**, take for A the lines of
`window(-10s, -5s, bookmark == B3)` and for B those of
`before(5s, bookmark == B3)`: what changed in the last 5 s before the
bookmark. A window that would end before it starts
(`window(-5s, -10s, X)`) is an error. On the command line,
[`filter --before / --after`](cli.md#filter-and-search) print the same with
the matches marked.

### The first line of each file or lifecycle

```
first(/SW version/)                  # the first SW version line of each file
first(/SW version/, ecu1)            # ... of each of ECU1's lifecycles
first(level >= ERROR, ecu1)          # each boot's first error
/SW version/ AND NOT first(/SW version/, ecu1)   # the repeats
```

`first(X)` keeps the first line the inner query keeps in each file of the
view (in a view sorted by time, each file's earliest). With a
[lifecycle](lifecycles.md) named (`ecu1` or `@ecu1`), the first in each of
its runs: a run lasts from its first line to the next one's, across files,
and lines before the first run are in none. Like a window, the inner query
runs once over the view before the search.

## How the boxes read what you type

In the GUI's **Auto** mode (the default), you can type words, a query, or
both:

| Typed | Read as |
|---|---|
| `connection reset` | text `connection reset` |
| `level >= ERROR` | query `level >= ERROR` |
| `timeout AND level >= WARN` | query `"timeout" AND level >= WARN` |
| `NOT healthcheck` | query `NOT "healthcheck"` |
| `error and timeout` | text `error and timeout` (between plain words, lower-case `and`, `or`, `not` are words) |
| `level >= ERROR and timeout` | query `level >= ERROR and "timeout"` (next to a query part they are operators) |
| `[ERROR] disk full` | text (`[` isn't part of a query) |
| `apid == NAV` on a text log | text (a text log has no field `apid`; the preview says so) |

A run of plain words is one exact phrase, as typed. A whole box that is one
phrase is a fast text search. A box that doesn't make a valid query for
the open file is text, and the preview names the error. **Text** mode reads
everything as text (or a regex); **NFD** mode only as a query.

## Speed

Conditions are reordered so cheap ones run first. On a 1 GiB file
(release build, Windows): `level >= WARN AND raw ~ /timeout/` on text
34 ms, `apid == NAV AND level >= WARN` on DLT 30 ms, `raw ~ /timeout/` on
DLT 0.3 s (every message is rendered as text for it).
