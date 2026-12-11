# nerka

**A fast log viewer for big files.** Open a multi-gigabyte trace in a
second, filter it in milliseconds, plot the values your logs carry, follow
each device's boots, let checks point at known problems and keep the
queries you use in a library. Plain-text and JSON logs, automotive
**DLT**, and what travels inside **pcap / pcapng** network captures and
**MF4** bus recordings. Everything runs on your machine; bring your own AI
agent if you like.

![nerka on a demo drive: warnings and the timeouts query, picked from the Library for two ECUs, each colouring its lines; the timeouts query open in the Selection with its NFD (a level, a regex whose named group becomes the @timeout_ms signal, the $ecu parameter) and the Filter box holding what the picks expand to; speed and temperature plotted with bookmarks and a throttling threshold; a regex search for throttling in the bottom pane](docs/user/img/nerka.png)

**Download:** [latest release](https://github.com/lzoledziewski/nerka/releases/latest) (Windows, Linux, macOS on Apple Silicon) ·
**User guide:** [lzoledziewski.github.io/nerka](https://lzoledziewski.github.io/nerka/)

## Fast, on files of any size

Files are opened in place, never copied or changed, and indexed once. Then
every filter and search runs over the whole file, not just what's on screen,
and comes back in tens of milliseconds:

| On 1 GiB of | Query | Time |
|---|---|---|
| a text log | `ERROR` | 32 ms |
| a text log | `level >= WARN AND raw ~ /timeout/` | 33 ms |
| DLT | `apid == NAV AND level >= WARN` | 28 ms |
| DLT inside a pcap capture | `apid == NAV AND level >= WARN` | 28 ms |

The view scrolls through 100 million lines as smoothly as through a hundred,
and a 3 GiB capture with 30 plotted signals redraws its plot in about 12 ms.
(Release build, Windows.)

## From a bug report to its cause

A typical session, each step one click or one command away:

1. **Open what you were sent:** a DLT trace, a pcap, an MF4 recording and
   the app's text log, as one view merged by time.
   [Files and formats →](https://lzoledziewski.github.io/nerka/user/formats.html)
2. **See what's in it:** the time span, the lines per level, each ECU's
   **boots** and how each ended (planned, crash, lost), and what your
   **checks** found in each: in the window, or `nerka summary trace.dlt`.
3. **Narrow it down:** the **Filter** keeps the lines that matter
   (`level >= ERROR AND payload ~ /timeout/`), **Search** finds among them;
   queries from your **Library** do it in one click, each in its colour.
4. **Plot the values** around it (a speed, a temperature, an update's
   state) next to the boots, and measure with time cursors.
5. **Ask what's different:** **Patterns** turns a million lines into a
   page of messages; **Compare** lists what is new, gone or more frequent
   in the crashed boot than in the good ones.
6. **Keep and share it:** bookmarks with notes, a **preset** of the whole
   analysis for the next trace, a settings **bundle** for your team, an
   **anonymized** copy of the trace for a bug report. Close the window: it
   comes back from **🕘 Recent** as you left it.

An [AI agent](https://lzoledziewski.github.io/nerka/user/agents.html) can
take the same steps with the command line, or with you on your window.

## Plots that keep up with your logs

![the plot in its own window: speed, temperature with a throttling threshold, gear and update state as coloured bands, battery voltage; three ECU boots marked, two time cursors with Δt, and bookmarks with notes](docs/user/img/plot.png)

Any value in your lines can be plotted over time: give it a name with a
regex (`speed=(?<speed>\d+)`), pick a query from the library that
captures one, or take the named arguments of DLT messages described in a
FIBEX file. Then:

- **One lane per signal:** numbers as step lines, states (a gear, an
  update's progress) as coloured bands; dashed where the value is still the
  default.
- **Click a point** and the log jumps to the line it came from; the current
  line is a cursor in the plot.
- **Time cursors** A, B, … with the Δt between them, like a logic analyser;
  **bookmarks** with notes take part too.
- **Markers** for limits and thresholds (`throttling 90`), and each
  device's **boots** as labelled spans.
- **Docked** under the log **or in its own window**; **keep a plot by
  name** and open it on the next trace with all its lanes.
- Signals are queries too: `@speed > 100 AND level >= WARN`, `@gear.changed`.

[Signals and plots →](https://lzoledziewski.github.io/nerka/user/signals.html)

## A library of the queries you know

![the Library on the right with queries grouped by label, three picked in the Selection with their line colours, one query with a parameter picked for two ECUs, and a search for throttling](docs/user/img/library.png)

The questions you ask every trace ("warnings", "timeouts to this ECU",
"the update's state") become queries in a **library**, grouped by label and
shared with your team as plain-text files that merge well in git.

- **Pick** a few: the view keeps their lines, each in its own colour.
- **Refine**: a query can build on another (`errors` within `warnings`).
- **Parameters**: one `timeouts(ecu)` query, picked for ECU1 and ECU2,
  becomes two, each with its colour.
- **Signals for free**: a query's named regex groups become signals to
  plot.
- **Presets** save a whole analysis (picks, colours, values, the boxes'
  text, the checks and boots switched on) to run again on the next file,
  in the window or with `nerka summary --preset`.

A query is written in NFD, nerka's small query language: fields, levels,
regexes, parameters. The one open in the screenshot at the top:

```
## Sessions to one ECU that timed out; @timeout_ms: how long each waited.
query timeouts(ecu)  labels: network  color: red
    apid == COM AND level >= ERROR
    AND payload ~ /session \d+ to $ecu timeout after (?<timeout_ms>\d+) ms/
```

Picked for ECU1 and ECU2, it becomes two queries with the parameter filled in;
the Filter box shows the result, and `@timeout_ms` is a signal ready to
plot.

[The Library →](https://lzoledziewski.github.io/nerka/user/library.html)

## Boots, and checks for known problems

![ECU1's three boots in the Signals panel, each with its duration and outcome (planned, crash, open) and the issues found in it; the Checks pane with five checks, each overall and per boot: session timeouts, retransmit bursts, GPS fix lost, the highest temperature, the crash](docs/user/img/lifecycles-checks.png)

A **lifecycle** splits a trace into the runs of a device or an app: where
each boot starts (the uptime resets, a start message), how it ended
(planned, crash, lost) and where the log and the definition disagree.
**Checks** describe the problems you already know, in one line each, and
find them overall and per boot:

```
storm: lines ecu == ECU1 AND level >= ERROR; rate 25 per 1s; per ecu1
lost: lines /timeout/; missing /connected/ within 200ms
max temp: lines /temp=(?<t>[\d.]+) C/; value max; per ecu1
```

Bursts, gaps, an event without its answer, a sequence, a count or a value
out of range; a check can build on another. On the command line,
`nerka check -e 2 trace.dlt` lists each finding with its lines, and with
`--strict` its exit status tells a script whether an issue was found.
[Lifecycles →](https://lzoledziewski.github.io/nerka/user/lifecycles.html) ·
[Checks →](https://lzoledziewski.github.io/nerka/user/checks.html)

## What a log says, in patterns

![the Patterns window on a demo drive: 9,844 lines as 16 patterns, each with its share, its count, its context (ECU, application, context) and its template, slots as <*> and states with their values ({D|P|N}); the rare ones last: a panic, a service not responding, a shutdown](docs/user/img/patterns.png)

**🧩 Patterns** groups a log's messages into templates, the parts that
vary as slots (`gear={D|P|N}`, `session <*> to <*>`), the rarest first:
a million lines read as a page of messages. **⚖ Compare** puts two sets
side by side (two boots, a good run and a bad one, two files) and lists
the patterns and values new, gone or more frequent, or what stayed the
same. Experimental, and tunable on the trace at hand; `nerka patterns`
and `nerka compare` do the same on the command line.
[How patterns work →](https://lzoledziewski.github.io/nerka/user/patterns.html)

## Your AI agent, on your logs

nerka ships no model: bring Claude Code, Codex, Gemini CLI or another.
On its own, an agent analyses any file with the command line (JSON in
pages, a guide written for it: `nerka help agent`); with you, **🤖 AI**
opens it in a terminal working on your window through MCP (`nerka mcp`):
it reads what you have open, filters, plots and leaves its findings as 🤖
annotations you accept or undo.
[AI agents →](https://lzoledziewski.github.io/nerka/user/agents.html)

## And also

- **Every format by its content:** text (with multi-line records such as
  stack traces, and profiles that say where a line's time is),
  JSON Lines and pretty JSON (keys become fields), DLT (verbose, and
  non-verbose with FIBEX), pcap / pcapng and MF4 carrying DLT, SOME/IP or
  syslog. Several files open as one view, one after another or merged by
  time, each with its own time offset.
- **Your own protocols:** describe a datagram format in a
  [Kaitai Struct](https://kaitai.io) `.ksy` file and nerka reads it like a
  built-in one, no code and no rebuild.
- **Bookmarks with notes** that find their lines again in a changed file.
- **Recent sessions:** a closed window comes back with its tabs, filters,
  selection, plot and panels (**🕘 Recent**, `nerka-gui --restore`).
- **Several windows**, named if you like; move a tab to another one with
  its filter and search.
- **A command line with the same engine** and your saved setup:
  `filter`, `search`, `summary`, `check`, `lifecycles`, `patterns`,
  `compare`, `marks`, JSON output in pages and exit statuses for scripts.
- **Share safely:** `nerka anonymize` replaces every word of a trace with
  a made-up one, keeping its structure and patterns; **settings bundles**
  hand your library, plots, checks and signals to a colleague.

## Install

Download the archive for your system from the
[releases page](https://github.com/lzoledziewski/nerka/releases/latest) and
unpack it anywhere; there is no installer.

- **Windows:** `nerka-…-windows-x86_64.zip`. The binaries are unsigned, so
  SmartScreen may warn the first time.
- **Linux:** `nerka-…-linux-x86_64.tar.gz` (glibc 2.35 or newer, e.g.
  Ubuntu 22.04).
- **macOS (Apple Silicon):** `nerka-…-macos-aarch64.tar.gz`; clear the
  download mark once (`xattr -dr com.apple.quarantine <folder>`), then start
  `./nerka-gui`.

Each archive holds `nerka-gui` (the viewer), `nerka` (the command line),
examples (a demo drive with its queries) and the user guide. Building from
source: [CONTRIBUTING.md](CONTRIBUTING.md).

## First steps

Start `nerka-gui` and drop a file on the window, or:

```
nerka-gui trace.dlt                          # open a file (several: one view)
nerka-gui app.log --query 'level >= WARN'    # open and filter
nerka-gui --restore                          # the window you closed last
```

Type in the **Filter** box at the top (`timeout`, `level >= ERROR`,
`apid == NAV AND payload ~ /speed=\d+/`) and press Enter. `Enter` on a line
shows all of it, `m` bookmarks it, 📚 **Library** opens the library, 📈
**Signals** the signals to plot. The archive's demo drive shows the rest:
[try the demo](https://lzoledziewski.github.io/nerka/user/getting-started.html#try-the-demo).

The same engine on the command line:

```
nerka summary trace.dlt      # what's in it: time span, levels, boots, what checks found
nerka filter 'level >= ERROR AND raw ~ /SSL|CERT/' app.log
nerka search -i 'timeout|refused' app.log
nerka patterns --rare trace.dlt                      # the rarest messages first
nerka filter --json -m 50 'level >= ERROR' trace.dlt # for scripts and agents: JSON Lines, in pages
```

The [user guide](https://lzoledziewski.github.io/nerka/) has the rest,
from [getting started](https://lzoledziewski.github.io/nerka/user/getting-started.html)
to every command and option.

nerka is at 0.x: file formats, the query language and the window can still
change. Windows is where it is used most; Linux and macOS builds are tested
automatically.

## Contributing

Issues and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md)
(building, the rules of the code base, the project's working notes). Every
commit needs a DCO sign-off (`git commit -s`). Security problems: please
report them privately, see [SECURITY.md](SECURITY.md). Conduct:
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

Everything in this repository (the engine, the command-line tool, the
desktop viewer, the examples and the documentation) is licensed under
either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT),
at your option. The fonts it ships with keep their own licences
([licenses/](licenses)). Unless you state otherwise, any contribution you
submit is dual-licensed the same way, without additional terms.
