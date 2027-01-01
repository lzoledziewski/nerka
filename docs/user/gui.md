---
title: "The desktop viewer"
description: "The nerka desktop viewer: tabs, the Filter and Search boxes, the line window, bookmarks with notes, several files as one view, keyboard shortcuts and startup options."
---

# The desktop viewer

`nerka-gui` shows one **tab** per file, or per set of files opened as one
view. Each tab has its own filter, search, positions, bookmarks, signals
switched on and checks switched on.

## The two boxes

- **Filter** (at the top) decides which lines the **main view** shows:
  only the lines it keeps, or every line with no filter. **Clear** shows
  every line again (↑ in the box brings the filter back).
- **Search** (at the bottom) looks only among the lines the filter kept.
  Its hits are listed in the pane below it (click one to go there) and
  coloured in the view; `n` / `N` jump to the next / previous hit. The
  way back: right-click a line of the main view → **Show in search
  results** selects it there (or the next hit after it).

Each box has a **mode**:

| Mode | Reads the box as |
|---|---|
| **Auto** (default) | plain words are an exact phrase, filter syntax is a query, and they mix (`timeout AND level >= WARN`); a box that isn't a valid query is text |
| **Text** | literal text, or a regex with **Regex** ticked |
| **NFD** | a query only; on an error, **Search as text instead** |

**Ignore case** and **Invert** (the Filter box) apply to text and phrases.
A line under the box previews how it will be read (`→ text: …`,
`→ query: …`). Nothing runs until `Enter` or the button: ticking a box or
picking a mode only changes the box. The last mode picked is the default
for new tabs. 🕘 lists each box's history; picking an entry restores its
mode. See [Queries](queries.md) for the language and for how Auto reads
words.

## Lines

- **Enter** on a line (or the right-click menu's **Show whole line…**)
  opens the line window: for DLT and captures the header fields as a grid,
  then the message with its own line breaks and tabs; **Copy message** /
  **Copy line**; **Fields** lists every field a query can use on the
  line, its `level` first (what `level >= …` reads, in every format);
  the line's signals, a value that changed what was held
  before it coloured, with what it was (`was 10`), and for a lifecycle or
  an enum state how long it has lasted and has left (`+12.31 s from its
  start · 361.40 s to its end`, [How long a state
  lasts](signals.md#how-long-a-state-lasts)). Long lines also scroll
  sideways (Shift+wheel, ← / →).
- **Signals' values:** right-click a line → **Show signals** and tick some (or
  the **log** boxes in the 📈 Signals panel):
  lines that carry them show the values on a row above, in the main view
  and the search results, copied along with the line ([In the
  log](signals.md#in-the-log)).
- **Records** (the tab's menu → **Records…**, [Multi-line
  records](formats.md#multi-line-records)): a record of several lines is
  one row, folded (`▸ +38 lines`, → or a click unfolds it). The gutter
  numbers lines as the file does: a record by its first line, each of its
  lines when unfolded. A folded record a filter or search kept for a later
  line shows that line, its number first, and `(+2 more matching lines)`.
- **Selecting:** drag, Shift+click, double-click (a word), Shift+arrows,
  `Ctrl+A`. `Ctrl+C` copies the selection, or the current line.
- **Picked lines:** `Ctrl+click` (or `Ctrl+Space`) picks single lines
  anywhere; `Ctrl+C` copies them in file order. They stay when the filter
  changes.
- **Go to line:** `Ctrl+G`. A line the filter hides lands on the next kept
  one.

## Bookmarks

`m` toggles a bookmark on the current line; `b` / `B` go to the next /
previous one. The 🔖 Bookmarks panel lists them with their names (`B1`,
`B2`, … renamable) and **notes**. With text selected on the line, a new
bookmark is named after it (up to 40 characters; `timeout 2` when
`timeout` is taken), in either view and from the right-click menu too;
notes can show in the views (on a line of
their own above the line, or at its end). Bookmarks are saved next to the
log as `<log>.nerka-marks` and are anchored to their lines' content, so
they find their lines again in a changed file (one that can't is marked
`?`). In queries, `bookmark` is a field: `level >= ERROR OR bookmark`,
`bookmark ~ /fan/`.

**🤖 AI** in the top bar opens a terminal with your AI agent (Settings →
AI command) working on this window; **🤖 Agent** lists what it changed,
with ↶ Undo ([AI agents](agents.md#with-you-on-your-window-mcp)).

Bookmarks an [AI agent](agents.md) made (`nerka marks --add`) are
**annotations**: 🤖 and violet in the views, the plot and the panel, until
you accept them (✔ in the panel, or ✔ Accept all): then they are your
bookmarks. When the window gets the focus back it takes in bookmarks added
to the file meanwhile, and saving yours never writes over them.

## Several files

Files opened together (multi-select in **Open…**, dropping several,
`nerka-gui a.dlt b.pcap`) become **one tab**, one after another: in the
order they start when every file knows its times, else in the order given
(the command line does the same); each line is numbered in its own file (`@line` in queries). The tab's menu → **Files…** lists them: move, remove or add
files, turn protocols on or off per capture, pick a text file's
[profile](formats.md#profiles), move a file's times by an
[offset](formats.md#a-files-offset); below the list, how each file's time
was read. A text file whose lines have times shares a tab with DLT files
and captures. **Sort by time** in the
menu sorts all their lines by time (files that know it; lines of one time
in the order of the files, then of each file), for one file too. Files
that can't be sorted (one with lines but no times) leave the box
unticked, and the status bar names them; a file without lines doesn't
count. A field `file` tells the files apart in queries. See
[Files and formats](formats.md).

A tab's menu → **Reload** reads its files again from disk, keeping
the filter, search, selection and the line you are on.

Right-click a tab for **Close other tabs**, **Copy full path** (paths, for
several files) and, for a tab of several files, **Open the files as
separate tabs**; a middle click closes it.

## Panels and windows

| Button | Opens |
|---|---|
| 📂 Open… (`Ctrl+O`) | files, as one tab ([Several files](#several-files)) |
| 🕘 Recent | the last windows closed ([Recent sessions](#recent-sessions)) |
| 🔖 Bookmarks | this tab's bookmarks and notes ([Bookmarks](#bookmarks)) |
| 🤖 AI | a terminal with your AI agent working on this window ([AI agents](agents.md#with-you-on-your-window-mcp)) |
| 📚 Library (`Ctrl+Shift+L`) | the Library of queries and this tab's selection ([The Library](library.md)) |
| 📈 Signals | signals and lifecycles of this tab ([Signals](signals.md), [Lifecycles](lifecycles.md)) |
| ✔ Checks | checks and their results ([Checks](checks.md)) |
| 🧩 Patterns | this tab's lines grouped by message, in a window of its own ([Patterns](#patterns)) |
| 📈 Plot | the plot, shown or hidden for the window; each tab plots its own signals |
| 📷 (`Ctrl+Shift+S`) | copies a screenshot of the window to the clipboard |
| ⚠ after the file's size in the top bar | what wasn't read, one by one, with an export for a bug report ([What wasn't read](formats.md#what-wasnt-read)) |
| ⚙ (`Ctrl+,`) | settings ([Settings](settings.md)) |
| ℹ About (`F1`) | version, licence, the repository |

## Patterns

*Experimental.* **🧩 Patterns** opens a window of the tab's lines grouped
by the message they print: values masked, the parts where messages differ
as slots, and states with their values (`gear={D|P|N}`), as
[`nerka patterns`](cli.md#patterns-experimental) does. Nothing is grouped
until **▶ Run**, and a result stays until the next run; it says **Out of
date** when the file was read again, other lines or another field are
chosen, or the [pattern configuration](cli.md#the-pattern-configuration)
or the signals changed. How lines become patterns, and what a result can
and can't tell: [How patterns work](patterns.md).

![the Patterns window on a demo drive: 9,844 lines as 16 patterns, each with its share, its count, its context (ECU, application, context) and its template, slots as <*> and states with their values ({D|P|N}); the rare ones last: a panic, a service not responding, a shutdown](img/patterns.png)

- **Lines:** all lines, the filter result, one lifecycle (`@ecu1` and its
  number: every line during it, or with *its lines only* its own lines),
  or the lines of a filter you type (NFD). **Field:** the text
  grouped (default: a DLT message's `payload`, else the line).
- **Only** and **Ignore** (NFD), as in Compare, narrow those lines:
  `ecu == ECU1`, or leave out `apid == GPS OR payload ~ /heartbeat/`.
  Enter in any of these boxes runs, as ▶ Run does (▶ Compare in Compare).
- Files opened together in one tab are one set of lines: the same message
  in each is one pattern, never told apart by its file.
- **Each row:** its share and count of lines, the fields that tell it
  apart (`apid=NAV`) and the template, state values in colour. A click
  goes to its first line. **▸** unfolds its slots (each value with its
  count and first and last line, a click goes there) and its lines.
- **▾ Filter** puts its query, kept to the lines grouped (`(the lines
  chosen) AND (its query)`), in the Filter box and runs it; **🔍** searches
  for them among the filtered ones; **📋** copies the query alone. Sort by
  most lines, rarest first, or first line.
- **➕** (to the library) opens the Library's editor on a new query of its
  lines in the pack `patterns` (made if there is none), each state
  captured as an enum signal: `gear={D|P|N}` gives `@gear`. Nothing is
  written until the editor's **Save**.

**⚖ Compare** (in the same window) groups two sets of lines into patterns
together and lists what differs: patterns and slot values **new in B**,
**gone from B**, then those **changed** (more or less often, surest first;
the score is G², 10.8 or more by default), as
[`nerka compare`](cli.md#compare-experimental) does.

- **Show:** *New*, *Gone*, *Changed* and *Same*: the last (off at first)
  lists what is in both and scores less, most lines first, to confirm the
  same behaviour on both sides. **Rows:** patterns and values, the
  patterns only (no slot values), or the values only. Both list the
  results again without a new run, as the minimum score does.

- **A and B:** all lines, the filter result, the lines of a filter,
  lifecycles of `@name` by number (`2`, or a group: `2, 5-7`) or every one
  of an outcome (every `crash` against every `planned`): every line during
  them, or with *its lines only* their own lines; or another tab.
  With lifecycles, a row also says in how many of a side's lifecycles the
  pattern has lines (`A 3/3 · B 0/5`): a constant symptom, not a one-off.
- **Only** and **Ignore** (NFD) choose the lines of both sides first:
  `ecu == ECU1`, or leave out heartbeats that differ every boot.
- **Each row:** the lines in A and B, the change, the score, the pattern
  (for a value: its slot and value), and its first line on its side (a
  click goes there, in its tab). **⋮**: *Ignore this pattern / value*
  (hidden from the results; *Show ignored* brings it back), *Save as
  ignore rule* (added to the [pattern
  configuration](cli.md#the-pattern-configuration), so patterns and
  compares leave its lines out), *Filter to its lines* and *Search for
  its lines* (in this window's tab, all its lines: for another tab, copy
  the query there), *Copy its query*. The row under the mouse is lit, so
  its buttons at the right are easy to tell apart.
- In the Signals panel, **⚖** on a lifecycle compares it with the one
  before.

**🛠 Tuning** (in the same window) edits the [pattern
configuration](cli.md#the-pattern-configuration) on the lines at hand:

- **Settings** of both stages, each with **●** while it isn't the default
  (a click puts the default back), and beside it what raising or lowering
  it does; its name's hover says what it does, with an example. A change runs the patterns again on the
  same lines, and **Change** says what it did: patterns new and gone,
  joined and split (**Show** lists them).
- **Rules**, one per line, read top to bottom (▲ ▼ to move, − to remove);
  a rule that doesn't read says why. **➕** makes one from the scope fields
  (`apid`, `ctid`, …; empty: any), an action and its argument. The scope
  starts with the kind of file tuned: its [profile](formats.md#profiles)
  for text (`profile == sail_log`), its protocol for DLT or a capture of
  one (`proto == DLT`), so a rule made on one kind of file leaves the
  others alone; empty that field to widen it (a file of another kind has
  no such field, or another value: the rule never applies there). In 🧩
  Patterns, **⋮** on a row fills it from that pattern (keeping the kind):
  leave it out, at most so many slots here, keep a slot's values apart,
  keep a value out of slots.
- **Last run:** templates and patterns, and the templates kept apart by
  two new slots, a long side, or a rule.
- **Why:** tick **?** on two rows in 🧩 Patterns: where they differ, the
  words they share and what was needed, and the setting or rule that
  decides (stage 2 alone, on the patterns as they are).
- Nothing is written until **💾 Save** (the configuration file);
  **↺ Revert** goes back to it, **Load…** reads another file, **Export…**
  writes this one (e.g. for a bug report).

## Windows

`nerka-gui FILE…` started while nerka is open hands the files to the window
focused last, which opens them as tabs. `--new-window` starts a window of
its own; `--name NAME` names it. Windows share one configuration: when
another window changed packs, presets, plots, checks or signals, a bar
says what, with **Reload** and **Not now**; nothing is changed under you.
A tab's menu → **Move to window** moves it, with its filter, search and
selection: to a **New window**, or to one of the other open windows, listed
by name and active tab. Name windows (⚙ Settings → Name) to tell them
apart.

## Recent sessions

A window you close is kept as a **recent session**: its tabs with their
files (and whether they're sorted by time), the selection, the Filter and
Search boxes, which checks and lifecycles are on, the plot, the current
line and the panels shown. Each tab is kept as a preset and a plot of its
own, so a preset or kept plot a tab used comes back as the tab showed it,
with its name. Checks, lifecycles and signals are kept by name only: a
session uses your saved ones as they are when you open it (one given for
that window only, with `--check` or `--signal`, doesn't come back).
Bookmarks are next to the files already.

**🕘 Recent** in the top bar (and the window itself while no tab is open)
lists the last 15, newest first; hover one for its files. Picking one opens
it here when no tab is open, else in a new window. Closing that window
again replaces its entry; the same files closed again replace the older
entry. A file that is gone is named in the **Cannot open** window and the
rest of the session opens. `nerka-gui --restore` opens the newest one.

They are kept for this computer only: `%LOCALAPPDATA%\nerka\recent` on
Windows, `$XDG_STATE_HOME/nerka/recent` (`~/.local/state/nerka/recent`)
elsewhere, a `*.nerka-session` text file each; `--session FILE` opens one
(a file path in it that isn't absolute is read from the session file's
folder; what can't be opened is said in the window and on the terminal).

## Keys

| Keys | |
|---|---|
| `Ctrl+O` | open files (or drop them on the window) |
| `Ctrl+F`, `Enter` | focus the Filter box, run it |
| `n` / `N` | next / previous search hit |
| `Ctrl+G`, `Ctrl+L` | go to line |
| `Enter` on a line | show the whole line |
| `Ctrl+C` | copy the selection, or the current line |
| `Ctrl+click`, `Ctrl+Space` | pick single lines to copy |
| `m`, `b` / `B` | bookmark, next / previous bookmark |
| `Ctrl+Shift+L` | library and selection panes |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` (`Ctrl+PgDn`, `Ctrl+PgUp`) | next / previous tab |
| `Ctrl+W`, middle click on a tab | close the tab |
| `Ctrl+Shift+S` | screenshot to the clipboard |
| `Ctrl+,`, `F1` | settings, about |

## Command line options

```
nerka-gui [OPTIONS] [FILE]...
```

| Option | |
|---|---|
| `-q, --query NFD` / `-r, --regex RE` / `-t, --text TEXT` | filter the first tab (this wins over the filter of the queries picked with it, which still colour lines and give signals) |
| `--pack PATH` | load a query pack (file or folder) |
| `--pick ID`, `--require ID`, `-x, --exclude ID`, `--signal-pick ID` | put a library query (`pack.query`) in the selection (Include, Require, Exclude, Signal); `PACK.QUERY(NAME=VALUE, …)` adds an instance of it (repeat for several) |
| `-l, --pick-label LABEL`, `-R, --require-label LABEL`, `-X, --exclude-label LABEL` | the same for every query with this label (or one below it) |
| `--search-pick ID` | put a library query in the Search box |
| `-p, --param NAME=VALUE`, `--raw-param NAME=VALUE` | a library parameter's value (again: another value, an instance of each query using it); `--raw-param`: as regex syntax inside regexes |
| `--highlight ID` | colour the lines a picked library query matches |
| `--library` | show the library |
| `--signal SPEC`, `--lifecycle SPEC`, `--check SPEC` | a signal, lifecycle or check for this session (as the CLI's; not saved unless edited) |
| `--plot NAME`, `--plot-window` | plot a signal (in a window of its own) |
| `--patterns` | open the first tab's Patterns window and run it |
| `--marker NAME=VALUE[:LABEL]`, `--cursor TIME` | a line in a plotted lane, a time cursor |
| `--fibex FILE` | a FIBEX file for DLT non-verbose messages |
| `--new-window`, `--name NAME` | a window of its own, its name |
| `--restore`, `--session FILE` | open the newest [recent session](#recent-sessions), or a session file |
| `--screenshot PATH` | once the files are loaded, the signals collected and the plot drawn, save the window as a PNG and close it (for checks without a person at the screen); a plot in its own window is saved too, as `PATH-plot.png` (`shot.png` → `shot-plot.png`), and the Patterns window as `PATH-patterns.png` |
| `-h, --help`, `-V, --version` | |

The picks, `--pack`, `--fibex`, `--signal`, `--lifecycle` and `--check`
are [the CLI's](cli.md), spelled and read the same; one filter of `-q`,
`-r` and `-t` is given at most. A `--signal`, `--lifecycle`, `--check`,
`--param`, `--marker` or `--cursor` that doesn't parse is listed in an
**Options not used** window. The CLI's options for opening captures
(protocols, ports, records, merging) are settings in the GUI: ⚙ Settings,
and a tab's **Records…** and **Files…**.
