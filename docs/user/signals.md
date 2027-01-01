---
title: "Signals and plots"
description: "Signals and plots in nerka: values captured from log lines with regex groups, events and states, time signals, and plots with cursors, markers and bookmarks."
---

# Signals and plots

A **signal** is a named value that lines carry: a speed, a gear, a state, a
latency, the time. It is taken from the lines with a regex's named group,
used in queries as `@name`, and plotted over time.

## Defining a signal

```
speed=/speed=(?<speed>\d+)/
gear(g):enum=apid == NAV AND payload ~ /gear (?<g>\w)/
t:time=/^(?<t>\S+ \S+)/
ota(s):enum:per(ecu1):default(idle)=ecu == ECU1 AND /OTA state=(?<s>\w+)/
```

`NAME[(GROUP)][:PART]…=QUERY`: a line carries a value when the whole
**query** matches it and the regex group captured something. The group
defaults to the signal's name. Parts:

| Part | |
|---|---|
| `num` (default), `enum`, `time` | the kind: a number (decimal, float, `0x` hex), a text value, or a time |
| `all` (default), `filtered` | where events come from: every line, or only the lines the filter keeps (the panel and plot; a filter can't use such a signal) |
| `per(LIFECYCLE)` | reset at each start of a [lifecycle](lifecycles.md) instead of each file's start |
| `default(VALUE)` | the value before the first event (per lifecycle with `per`) |
| `value(EXPR)` | an [advanced value](#advanced-values) in place of the group's capture |

`off ` in front keeps a saved signal but doesn't compute it.

**Where signals come from:**

- signals you define: the 📈 **Signals** panel's form (saved for every tab
  in `%APPDATA%\nerka\signals`, and used by the
  [command line](cli.md#what-you-saved) too), `--signal SPEC` (CLI; GUI:
  for the session);
- the **named groups of the queries in the selection** (Include or Signal
  role, [the Library](library.md)): their kind is guessed from the first
  values; the pack can give them options (`signals: t:time,
  s:enum:per(ecu1):default(idle)`), the panel can change them for the tab;
  instances of a parameterised query give a signal each where the group's
  name uses the parameter (`drops_$cam`: `@drops_CAM1`, `@drops_CAM2`;
  [instances](library.md#instances-of-a-parameterised-query));
- the file: `@time` for files that know their lines' times (DLT,
  captures, text files whose [profile](formats.md#profiles) reads a time:
  by default the date-time each line starts with), moved by the file's
  [offset](formats.md#a-files-offset); and `@line`, every line's number in
  its own file (a record: its first line), also in a tab of several files;
- a text file's [profile](formats.md#profiles): its `signal` clauses, for
  its files only, shown as `profile NAME` and changed in ⚙ Settings →
  Profiles… (a signal of yours with the same name wins);
- [lifecycles](lifecycles.md) (`@ecu1`, the lifecycle's number) and
  [checks](checks.md) (`@storm`, a count of what the check found).

## Advanced values

`value(EXPR)` works out a line's value instead of taking a group's
capture: the line carries a value where the query matches, as before.
In the Signals panel's form: **Advanced**, then **Value** in place of
**Group**.

```
active:value($s == started)=/engine (?<s>started|stopped)/
kmh:value($v * 3.6)=/speed=(?<v>\d+)/
starts:default(0):value(@starts + 1)=/engine started/
state:value(if($c == 1, on, off))=/state=(?<c>\d)/
ticks:default(0):value(if($m == reset, 0, @ticks + 1))=/(?<m>tick|reset)/
speed_at_reset:value(@speed)=/ECU reset/
gap:value(@t_rx - @t_tx)=
```

- `EXPR`: numbers, text (`'…'`, or a word: `$s == started`), `$g` (a
  named group of the query's regexes), `has($g)` (1 if the group matched),
  `@x` (another signal's state on the line, as a filter reads it: an
  event on this line counts), `@x.elapsed`, `@x.remaining`, `+ - * /`,
  `== != < <= > >=` and `and or not` (giving 1 or 0), parentheses, and
  `if(CONDITION, THEN, ELSE)`: THEN where the condition holds (a number
  not 0, a text not empty), else ELSE, only that side worked out; nested
  for more than two (`if($c == 1, on, if($c == 2, standby, off))`). Two
  values that read as numbers compare as numbers, else as text. At most
  1,024 characters, nested at most 64 deep.
- The signal's **own** `@name` is its state before the line: `@starts +
  1` counts (from its `default`, again at each file, once in a view
  sorted by time, or at each lifecycle with `per`). It needs the
  `default`: without one there is no state to start from, and the signal
  says so (⚠).
- A value that needs what isn't there (a group that didn't match, a
  signal without a state, a division by zero, text where a number is
  needed) is none: the line carries no value.
- Its kind: given (`:num`, `:enum`, `:time`), else `enum` when the value
  is a text (`value(idle)`, or an `if` with a text on both sides), else
  `num`.
- The query still can't use signals; only the value reads them.
- **Without a query** (`gap:value(@t_rx - @t_tx)=`) the value is worked
  out again on every event of a signal it reads. A filter can't use such a
  signal (nor one whose value reads it); the panel, the plot and the line
  window show it.
- **In the Library**, a value belongs to its query: each picked query
  that gives a signal can give it a value of its own (the query editor's
  **Signals**, saved in its `signals:` line), so `engine started` sets
  `@active` to 1 and `engine stopped` to 0 ([The Library](library.md)).
  A line several of them match takes the first picked one's (⚠ on the
  signal's row); the signal's row (**query ← 2 ƒ**) lists each query's
  value and opens the query in the Library.
- Signals whose values read each other in a circle are an error naming
  it; so is reading a `filtered` signal. Lifecycles don't reset on or
  take their time from a signal with a value.

## Events and states

A line that carries a value is an **event**; the **state** is the value the
signal holds from one event until the next (already the new value on the
event's line). In a view of several files one after another, a state
doesn't carry over into the next file (unless the signal is `per` a
lifecycle). In a view **sorted by time** (a tab's **Sort by time**, `nerka
--merge`) the files are one timeline: a state set by one file's line
holds on the other files' rows until the signal's next event, from
whichever file, so a value can combine two files' signals
(`@t_rx - @t_tx`, one ECU's log against another's). A signal whose lines
come from several ECUs or files keeps them apart in its query
(`ecu == ECU1 AND /gear=(?<gear>\w)/`), or by lifecycle with `per`.

```
@speed > 100            # state
@gear.event == D        # a line that carries D
@gear.changed           # a line where the value changed
@time >= "2025-10-18 10:00:00"
@t < "00:00:30" AND level >= ERROR
```

### How long a state lasts

`@x.elapsed` is how many seconds the line is into the signal's state,
since its value last changed (the same value again doesn't start it
again; nor does a state start again where it carries on); `@x.remaining`
is how many are left until it changes. Compare them with a duration
(`500ms`, `12s`, `2m`, or a number of seconds):

```
@ota == downloading AND @ota.elapsed > 60s     # an update stuck downloading
@gear.elapsed > 10s                            # whatever the gear, unchanged for 10 s
@gear == D AND @gear.remaining <= 2s           # the last 2 s in D
```

A state also starts where its file starts, and, for a signal `per` a
lifecycle, where the lifecycle starts. A line without a time, a line
before the first value (with no default), and, for `.remaining`, a line in
the last state have none. Where time goes back in the view (files one
after another whose times overlap), the seconds can be less than 0.

For a [lifecycle](lifecycles.md#using-lifecycles) they count from its
start and to its last line: `@ecu1.elapsed <= 12s` is the first 12 s of
each of ECU1's boots. The line window (`Enter`) shows both for each
lifecycle and enum state on the line (`for 12.50 s · 17.50 s more`).

A `time` signal reads dates in many forms (`2025-10-17 10:00:01`,
`17 Oct 2025`, `Oct 17, 2025`, `17/Oct/2025:10:00:01 +0200`, `20251017T100001`),
times of day (`10:00:01,250`, `9:05 PM`; a day is added at each midnight),
zones (`Z`, `UTC`, `+02:00`) and plain numbers (seconds since 1970, or ms,
µs, ns). It is the clock lines are plotted at in a text file.

## The Signals panel

📈 **Signals** lists the tab's signals with their kind and their state on
the current line: `• event` when the line itself carries it, else `↑ N`
(the line of the event that set it; click to go there). The boxes in front
are **plot** ([Plots](#plots)) and **log**: its values above the lines that
carry it ([In the log](#in-the-log)). ✎ edits, − removes,
the checkbox at the end switches a saved signal or lifecycle on or off in this tab
only, as checks are: other tabs keep theirs, new tabs start as it is
saved, and a [preset](library.md#presets) can say which. **New signal or
lifecycle** adds one. The line window (`Enter`) lists the line's own signals, a
value that changed what was held before coloured (`was 10`), and below,
folded, the others' states held from earlier lines. Long names, as FIBEX
arguments have, show whole where the panel is wide enough (drag its edge);
a cut one (`@free_sl…m1234_0`) shows whole on hover.

With FIBEX files loaded, their part is below the signals and lifecycles,
in the room those leave. Drag the line between them for more of either; a
double click on it goes back.

A query's or FIBEX signal's kind, scope and ⚙ (lifecycle, default) change
it **in this tab only**. A query signal changed so shows ●; 💾 (**Save
to pack**) writes its options into the `signals:` line of the picked queries
with that group (a library query: into its pack's file; an edited one keeps
them until it is saved), ↺ goes back to what the pack gives. Nothing is
written to a pack without that click. A signal several queries capture
merges their events; if they give it different options, its row shows ⚠
(hover: who gives what), the first picked query's options are used, and
💾 writes them into all of them so they agree.

A signal an [agent](agents.md) defined shows 🤖: it stays with its file
(back whenever the file is opened), not among your saved signals. **Keep**
saves it with yours (every tab has it from then on, ✎ and the checkbox as
for your others); **−** takes it off and forgets it.

**Filters first:** once a file is read, its signals' events, lifecycles,
checks and plot lanes are worked out in the background. An open, a filter
or a search goes first: the background work waits while one runs and only
takes the CPU nothing else wants, so filtering and the window stay quick
while it works, also on a slow disk or a network share.

**One name, several sources:** a name has one signal. Yours (saved, or
`--signal`) win over the file's own `@time`, a
[profile's](formats.md#profiles) over a FIBEX argument's, and those over a
query's group, and all of them over an agent's. The one that wins shows ⚠
after its name; the hover says what it hides.

## In the log

Right-click a line → **Show signals** lists the signals it carries, with
their values. Tick the ones you want: from then on every line that carries
one has a row above it with their values, and what a value was before it
changed. The main view and the search results show the same signals, ticked
in either, or with the **log** box in the
[Signals panel](#the-signals-panel):

```
📈 @speed = 40 · @gear = N
10:00:01.250 ECU1 VEH st 3 1 0 40 17 0 0 255 1 8 0 2 101 0 0 4 1 0 88 N
📈 @speed = 42 (was 40) · @gear = D (was N)
10:00:01.500 ECU1 VEH st 3 1 0 42 17 0 0 255 1 8 0 2 101 0 0 4 1 0 88 D
```

- Values stand in the order you ticked them; a changed one is coloured.
  The menu stays open for several ticks; **Show all of this line** ticks
  the rest, **Show none** clears them, and signals shown that this line
  doesn't carry are listed below, to untick.
- **Copied lines** take their values along, as a `//` line before the
  line: `// @speed = 42 (was 40) · @gear = D (was N)`.
- **Bookmarked lines with their values:** search for `bookmark` (Query
  mode) and copy the results: each line comes with its note and its
  signals.
- **Only where a value changes:** filter with `@speed.changed` (or
  `@speed.changed OR @gear.changed`).
- `was` is the state held before the line in the whole log, as
  `@speed.changed` reads it, so with a filter it may come from a hidden
  line (a `filtered` signal's: from the lines kept). It starts again where
  the state does: at each file, or each lifecycle with `per`.
- The choice is the tab's, for as long as it is open; it isn't in presets
  or sessions.
- An argument of a [FIBEX](#fibex-arguments) message can be ticked too; it
  becomes a signal of the tab.

## Plots

![the plot in its own window: speed, temperature with a throttling threshold, gear and update state as coloured bands, battery voltage; three boots of ECU1 marked, two time cursors with Δt, bookmarks with notes](img/plot.png)

Tick a signal's plot box (or `--plot NAME`) to plot it under the main view:
one **lane** per signal on the time axis. Each tab has its own lanes; the
plot itself is shown or hidden for the whole window (📈 Plot), so it stays
open when you switch tabs. A number is a step line, an enum
coloured bands, and an **events** box ticks where values arrived. The
current line is a cursor. A lane shows the state as the panel does: before
a signal's first event in each file (the view's, sorted by time; or each
lifecycle, with `per`), its
default dashed (a pale band for an enum), or nothing if it has none.

An enum's state too short to see at the zoom is never left out: a state
narrower than 3 pixels is drawn 3 pixels wide, in a lighter shade of its
colour and under a small ▼ notch on the lane's top edge (shorter than
drawn), and several within one pixel become such a column split into
their colours. A band without a notch is as long as it looks. Hovering
there names them: *near here: error ×2, idle ×2 (4
changes in 60 ms): zoom in to see them*; values that came at the same time,
which no zoom shows apart, are *4 changes at the same time*.

- **Navigate:** the wheel zooms, drag pans, double-click shows all; hover
  shows a value; click goes to the line. The zoom stops where the times
  can't be told apart any closer: a few tenths of a millisecond across
  the plot for dated times (a DLT trace, a dated log), 1 ns for times from 0.
- **Time cursors:** right-click → place cursor A, B, …; Δt between them is
  shown (like a logic analyser); one too long for the space between two
  close cursors or bookmarks goes on a row below, with a tick up to its
  span, and every span shows its Δt on hover. Drag a cursor to move it. Clicked near a
  change of a signal (the lane under the pointer first, else any lane),
  the menu also offers **Place cursor C at the change of @gear**: exactly
  where the value changed.
- **Value markers:** right-click a number lane's name → add a horizontal line
  at a value (a limit, a threshold); the same menu sets the y axis.
- **Lanes:** drag a lane's name to move it, or right-click it → **Move up**,
  **Move down**, **To the top**, **To the bottom**, or **✖ Remove from the
  plot** (its tick in the Signals panel goes too; tick it again to plot it
  again). A signal with a lane per lifecycle key loses all of them.
- **Bookmarks** show as red lines with their names and notes and take part
  in Δt (an agent's [annotations](agents.md) in violet with 🤖; the 🔖 and
  🤖 checkboxes show or hide each); the plot's menu bookmarks the nearest event of the lane you
  clicked, or, clicked near a change, **the change of @ota** (the line
  where the value changed), with a **name** (empty: `B1`, `B2`…, or the one
  it has) and a **note**.
- Cursor and bookmark lines are drawn under the signals, so a value
  changing on the same x stays visible.
- **Kept plots:** ⋮ → **Keep this plot as…** (this session, `•`) or **Save**;
  the list at the left switches between plots; a saved plot opens on other
  files with all its lanes. Changes to a kept plot are kept only with
  **Keep changes** / **Save**.
- **⧉ Own window** moves the plot into a window of its own
  (`--plot-window`), titled with the window's name; **⧉ Dock** puts it
  back. The last choice is kept: new plots open docked or in a window as
  you last left them, also after a restart. The window opens where it was,
  maximized if it was, and stays open while its tab reads its files again
  (Reload). Closing it closes the plot (📈 Plot opens it there again). 📷
  in its header copies the plot as an image.
- [Lifecycles](lifecycles.md) show as labelled spans on the plot.

```
nerka-gui app.log --signal 't:time=/^(?<t>\S+ \S+)/' --signal 'lat=/latency_us=(?<lat>\d+)/' --plot lat
nerka --signal 'lat=/latency_us=(?<lat>\d+)/' filter '@lat > 9000' app.log
```

## FIBEX arguments

A DLT non-verbose message described by FIBEX has named arguments; they are
signals too (the line window lists them), and can be plotted
(`--plot NAME` with `--fibex FILE`).
