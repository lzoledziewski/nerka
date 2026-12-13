# History

The dated log of the project, newest first; append-only: add an entry at the top when `status.md` changes. Moved from `status.md` on 2026-11-10, word for word: its "Last update" line (each update with the ones before it) and its "Next steps" as they stood then, which tell what was built when and why. Where the moved text says "above", "below" or "this file", it means the old `status.md`: its sections are now `status.md` (state, pending decisions, limitations, licensing), `gui-decisions.md`, `features.md` and `history.md`.

## 2026-12-13

Captures read TCP streams, DoIP / UDS (a shipped definition, requests
paired with their answers) and SOME/IP service discovery and TP
(`tcp-and-diagnostics.md`).

## 2026-12-12

0.4.1-alpha.1 prepared (a pre-release of what is on `main`; owner: PR,
merge and tag `v0.4.1-alpha.1` once CI is green; 0.4.0 stays GitHub's
Latest): how long a state lasts (`@x.elapsed`, `@x.remaining`), one
command line for `nerka` and `nerka-gui`, a filter given at start winning
over the picks', the README and guide showing a session from report to
cause, the refactorings and review fixes since 0.4.0. Work goes on toward
0.5.0 (owner).

One command line for `nerka` and `nerka-gui` (pending decision 6 closed;
owner): the shared options defined once in core, `-q` the filter in both,
library picks by `--pick` and the Selection's roles; the GUI keeps reading
files by its Settings (`features.md` → "Command line").

## 2026-12-11

Signals know how long a state lasts: `@x.elapsed` / `@x.remaining`
(owner: from the value's last change; a lifecycle from its start to its
last own line), in queries everywhere and in the line window
(`features.md` → Signals, "Time in a state").

## 2026-12-03

0.4.0 prepared (a release; PR, merge and tag `v0.4.0` once CI is green):
the CLI using nerka-gui's saved settings and `nerka summary`, presets
naming their tab's checks, lifecycles and signals (switched per tab),
recent sessions (`nerka-gui --restore`, `--session`; format
`nerka-session 1`), the plot shown per window, a text log beside a DLT
read as its own lines, bookmarks named after the selected text, Δt
labels that don't fit on rows below, local time by default in the CLI;
the review 2026-11-29's fixes. A minor version (owner): presets saved
now aren't read by 0.3.1, the CLI's time default changed, an agent can't
change the user's bookmarks. Verified: the review gate `--full` on
Windows, fmt, clippy and the tests in the Linux VM.

A DLT or capture row's `raw` in a view of several files is its file's
own, as alone (owner: each file's own row; the mixed row is for
display), as a text line's is since 12-01.

Before the release the owner chose which open findings to fix and
accepted the other S2s for it; a short review of the commits since the
last one followed (`review/2026-11-29-findings.md` → "Before the
release"). Benchmark baseline `bench-2026-12-02.tsv`.

## 2026-12-01

After review 2026-11-29: R6 decided (owner: option A) and built, a text
line beside a DLT is its own line to queries (`raw`, `payload`), in JSON
`raw` and to patterns.

## 2026-11-30

The plot is shown or hidden for the window, each tab keeping its lanes
(owner; `gui-decisions.md`).

## 2026-11-29

Plain signals are switched per tab, as lifecycles and checks are, and a
preset names the ones on (`signals NAME…`; owner); `summary --preset`
runs them. A preset doesn't name a plot (not for now).

A session is built on presets: per tab an anonymous preset and plot,
checks, lifecycles and signals by name only (owner); a session no
longer writes out a window's own `--check` / `--signal`.

Review 2026-11-29 (`review/2026-11-29-findings.md`) of all unpushed
work: the gate with the benchmark, Linux, nine reviewer agents; three
S1s fixed on its branch (an agent's bookmark over the user's own, a
bookmark inside a record landing in another file, a moved tab's file in
a shared temp folder); 21 findings open.

Recent sessions built (`workspaces.md`, step 1): a window is kept on
close (`<state>/nerka/recent`, the last 15), **🕘 Recent** and
`nerka-gui --restore` / `--session FILE` bring it back; open
choices listed there. The CLI shows local time when nothing is saved,
as nerka-gui does.

Saved sessions designed, not built (`workspaces.md`):
recent ones kept on close and named ones for a ticket, one format and
one per window; tabs as embedded presets, the rest referenced; a file
that is gone is an error (no Locate…).

## 2026-11-28

A preset names the checks and lifecycles on in its tab (references, not
definitions); lifecycles are switched per tab, as checks are.
Using a preset sets both in its tab; `summary --preset` runs them.

Review 2026-11-28 (`review/2026-11-28-findings.md`): the gate with the
benchmark, Linux, nine reviewer agents; three S1s fixed on its branch (a
window's token file readable by others on Unix, `bookmark` in a view of
several files, `nerka check`'s line numbers); 40 findings open. R12
decided and built: the CLI shows and reads times as
nerka-gui does and merges several files when its tabs last did
(`--utc`, `--keep-order`; `--no-saved`: UTC, in order); JSON stays UTC.

`nerka summary` built (core, CLI; `features.md` → "Summary of a file"):
the file, its lifecycles run by run with the checks' issues in each, the
checks' results, and with `--preset` the preset's filter's lines. The CLI
now uses what nerka-gui saved (checks, signals, lifecycles, how captures
and files are read; `--no-saved`) and opens several files in the order
they start, as the GUI does. Verified: the workspace's tests, clippy and
the review gate on Windows.

## 2026-11-27

0.3.1 released: merged into `main`, tagged `v0.3.1`.

0.3.1 prepared (a release; PR, merge and tag `v0.3.1` once CI is green):
what 2026-11-26 lists after 0.3.0. Verified: the review gate `--full`
on Windows (its `cargo doc` failure, three doc links, fixed), fmt, clippy
and the tests in the Linux VM (a test of a Windows path failing there,
fixed).

## 2026-11-26

After 0.3.0, on branch `claude/status-messages`:
`around(10s, -5s, X)`, a negative side for a window apart from the line
(owner's proposal: comparing −10…−5 s with −5…0 s before a bookmark);
the pattern rule `prefix /REGEX/` (owner: a tuning rule for any source,
not profile fields), its named groups fields of the line, the queries
pinned to them; an agent defining signals (owner's request): MCP
`add_signal`, remembered per file
until the user keeps it (Signals panel: 🤖, Keep, −), and `remove_signal`
for its own, after asking the user; MCP `checks`, the user's checks and
their results read from the window (`check --json` built in core too).
Fixes: the window's messages (🤖 AI's "not installed"
among them) shown while a tab is open; 🤖 AI running the program as
found (Linux: `~/.local/bin` not on the terminal's PATH). Checked in the
Linux VM: a real terminal through `terminal::open` starting `claude` on
the window.

Then, evaluated on LogHub (Hadoop, OpenStack, BGL, HDFS_v1: their
published labels; CLI and MCP; findings in this session, no-ledger):
patterns' slot values read from the lines where stage 2 made the slot
(a value "changed" at line 65 536, a chunk's end); chunks of 256 K lines
(owner); non-verbose DLT grouped by message id, a run of hex bytes one
value (owner); a tuning rule starts scoped to the file's kind, its
profile or protocol (owner, `gui-decisions.md`); the guide's "How
patterns work" (owner); a `--profile 'NAME: …'` without `name` or
`first` forced, and a hint giving the profile when a line's time comes
after a word; MCP `lifecycles` in pages, and one that can't be read on
the tab no longer failing the others; the plot's own window closing on
Wayland, and its picture for an agent. Measured in `patterns.md`; a
`chunk` setting planned there.

0.3.0 released: PR #36 merged into `main`, tagged `v0.3.0`; what 2026-11-25
lists, and the Patterns window's picture in the guide (`nerka-gui
--patterns`). Verified before the merge: the review gate `--full`, the
1 GiB benchmark within 15 % of `bench-2026-11-14.tsv` with the same
counts, CI on Linux, Windows and macOS; the Linux VM run was abandoned
(the VM unstable), after its fmt and clippy passed.

## 2026-11-25

0.3.0 prepared (a release), after 0.3.0-alpha.2:

- **AI preparation** (`ai.md`): workflow A, an agent with the CLI
  (`--json` in pages, `help agent` / `help skill`, `marks` with an
  author); workflow B, `nerka mcp` on the user's window (tools to read,
  filter, bookmark as annotations and plot; every change listed and
  undoable; the 🤖 AI terminal with Claude Code, Copilot, Codex and
  Gemini presets, a client not installed said). Evaluated on real bug
  reports with public logs (`ai-evaluation.md`); what the agents tripped
  over fixed.
- **Records** (`records.md`): `end=`, lines outside records
  (`outside=one|rows`, the field `outside`), the file's numbering
  everywhere, the line a folded record matched on.
- **Patterns** (`patterns.md`): Compare lists what stayed the same, and
  patterns or values only; the setting `lone-word`; tuning in every build.
- **Text times:** logfmt's `time=`; a log with a tool's output between its
  timed lines.
- **The window:** changed signal values coloured in the line window, Show
  in search results, a plotted signal that fails left out and said, FIBEX
  Load at start, the Signals list keeping its room beside FIBEX, resizing
  a window over a view no longer scrolls it.

## 2026-11-24

An agent's annotations in the window (owner: a distinct glyph, the original idea of annotations, and accepting one into a regular bookmark; the 🤖 icon kept; the plot with a checkbox of its own; CI's screenshot to show it on macOS too): 🤖 and violet in the note rows, the stripe, the hover, the plot's cursors and Δt, the 🔖 panel and its button; ✔ Accept / ✔ Accept all (`Bookmarks::accept`); the plot's 🤖 checkbox not kept with a kept plot (no plot format change); `B3 (ai)` gone from the views. CI's GUI screenshot now has a bookmark and an annotation (`nerka marks --add`). Found on the way: 🤖 isn't in egui's fonts, it comes from the system's emoji font (egui 0.37's fontique fallback).

AI preparation, step A2 built (`ai.md`, branch `claude/ai-prep`): `nerka help agent` (an agent's guide in one read, `cli/src/agent_guide.md`; a test runs every `nerka` command in it) and `help skill` (the same with a SKILL.md header); `nerka marks --add LINE --note --name --by` / `--remove`; bookmarks with an author (`ai` by default from the CLI) in a fifth sidecar column (old sidecars read as before; an older nerka keeps such a bookmark without its anchor); `Bookmarks::merge` (three-way) so a window takes in an agent's bookmarks when it gets the focus back and never writes over them; `B3 (ai)` / 🤖 in the window, taken in at once (assumed while building; owner, the same day: keep it); user guide `agents.md`.

AI preparation, step A1 built (`ai.md`, branch `claude/ai-prep`; review R10 fixed): `--json` on `filter`, `search`, `lines`, `marks` (JSON Lines), `open`, `patterns`, `compare` (one object); JSON hand-written in core (`core/src/json.rs`: value, writer, parser with a depth limit) and the objects built there (`core/src/agent.rs`), for the MCP bridge later; `-m N`, `--skip N` (`-c` counts all); grep's exit status (0 found, 1 none, 2 an error; `--strict` and import's invalid items stay 1); `nerka help nfd` (the grammar now in `core/src/dsl/grammar.txt`) and `help fields FILE`; text from stdin (`-`); `tools/bench.sh` takes exit 1 as no match.

AI preparation designed (`ai.md`, branch `claude/ai-prep` from `claude/patterns-review`, not built). The owner's goals: an MCP server, ease of use over the CLI with structured output, and an AI of the user's choice on the same session that bookmarks and annotates findings and uses the plot. Two workflows (owner): the CLI for an analysis the AI does, MCP for assisted analysis. Settled: JSON hand-written; grep's exit status (0 / 1 / 2) by default; bounded output one version of each (context by time only, as `before` / `after` / `around` and `filter --before / --after` already do it; R10's `-A / -B / -C` dropped; `-m N`; `--skip N`, since `--offset` moves a file's times); an external terminal started from the window, the AI's changes direct but listed and undoable, bookmarks with an author. No MCP without a window (the CLI covers it); the bridge `nerka mcp` in the CLI over stdio, reaching the window through `instance.rs`'s loopback port (not MCP over HTTP from the window). The design is settled; next: step A1. R10 (the CLI for scripts and agents, postponed 2026-11-10) is step A1.

0.3.0-alpha.2 (a pre-release, owner: "let's prepare next alpha, before that full verification round"; on `claude/patterns-review`, not pushed, merged or tagged): the patterns after the owner's first use of alpha.1 (no grouping by file, covered patterns joined, ▾ Filter / 🔍 Search kept to the lines grouped, Only / Ignore, lit rows, Search from Compare, the tuning settings explained, Enter runs), lifecycles' `uptime QUERY` and lifecycles as every line during them, `before` / `after` / `around` in NFD and `filter --before / --after`, and the sshfs fix (`claude/sshfs-per-frame-open`: a read DLT file or capture not opened again every frame). Verified: the review gate `--full --bench` passed (fmt, clippy, tests, `cargo doc`, `cargo deny`, fuzz 3000 rounds; every query within 15 % of `bench-2026-11-14.tsv`, after `bench.sh compare` learned to read a baseline with CRLF line ends; WARN: `core/src/pattern.rs` 2827 and `ui/src/main.rs` 6218 non-test lines); fmt, clippy and tests in the Linux VM (core 428, GUI 171, CLI 18, integration 7), where Rust 1.100's clippy found two index loops 1.99's let pass (fixed).

Lifecycles and windows (owner, 2026-11-24; branch `claude/patterns-review`): `uptime QUERY`, an optional clause (and form field) naming the lines whose uptime counts, so messages logged with uptime 0 don't reset a lifecycle yet stay its lines; Compare's and the Patterns window's lifecycles as every line during them by default (*its lines only* a checkbox), ▾ during in the Signals panel; windows around a condition in NFD, `before(DUR, X)`, `after(DUR, X)`, `around(DUR, DUR, X)`, and `filter --before / --after` for scripts and agents (`features.md`).

Patterns after the owner's first use of 0.3.0-alpha.1 (branch `claude/patterns-review`, on `claude/sshfs-per-frame-open`): the assumptions reviewed (`patterns.md` → Reviewed by the owner); the file no longer a context field (a tab's files are one set); a pattern whose lines another's query takes joins it (LogHub: lines another query takes 0.064 → 0.031, FGA 0.748 → 0.760, WGA 0.914 → 0.949, GA unchanged); ▾ Filter / 🔍 Search keep to the lines grouped; Only / Ignore in the Patterns window. 0.3.0-alpha.1 released the same day (PR #34 merged, `v0.3.0-alpha.1` tagged, the pre-release published); its branch's history was rewritten first to drop a real log format's words from tests and docs (owner).

0.3.0-alpha.1 (a pre-release, prepared unattended: owner, 2026-11-24, "once plan is finished, prepare new alpha release and run full verification"; committed on `claude/patterns`, not pushed, merged or tagged): patterns, experimental, in the GUI and the CLI as below (the Patterns window, Compare, the tuning pane, the pattern configuration, ➕ To library, `nerka anonymize`), with 2026-11-23's filtering before background work and plot pan / zoom fixes (PR #33, merged into `main`). Before the bump: the review gate `--full --bench` on Windows passed (fmt, clippy, tests, `cargo doc` after fixing four links to private items, `cargo deny`, fuzz 3000 rounds; every query within 15 % of `bench-2026-11-14.tsv`, most a few % faster; WARN: `core/src/pattern.rs` 2633 and `ui/src/main.rs` 6207 non-test lines), fmt / clippy / tests in the Linux VM passed (core 422, GUI 166, CLI 17, integration 7), patterns of the demo drive and the 1 GiB files byte-identical to before α3's pooling, LogHub unchanged (GA 0.751, FGA 0.748, WGA 0.914). The assumptions taken: `patterns.md` → Assumptions to review.

Patterns, round 1 of `patterns.md` (branch `claude/patterns`): the pattern configuration in core, one global file (`<config>/nerka/patterns`) of settings (the engine's constants until now) and rules scoped by the fields lines are grouped by (`keep`, `value`, `literal`, `max-slots`, `apart`, `header`, `no-merge`, `ignore`, `set`), a bundle kind of one item, and `--pattern-config` / `--set` / `--rule` for `patterns`, `compare` and the LogHub benchmark. The plan's six questions were answered by the owner on 2026-11-23. Defaults score as before on LogHub (GA 0.751, FGA 0.748, WGA 0.914); the plan's host-name rule, given with `--rule`, 0.776 / 0.777 / 0.922. Then α1, the Patterns window: 🧩 Patterns in the top bar opens a tab's own window, nothing grouped until ▶ Run (owner, 2026-11-23), on all lines, the filter result, a lifecycle or a typed filter; each pattern unfolds into its slots and lines, goes to its lines, filters or searches by its query; a result says when it is out of date. Then α2's Compare: ⚖ in the Patterns window compares two sets (lifecycles by number or every one of an outcome, the filter result, a typed filter, another tab), Only / Ignore choose the content, rows can be ignored and a pattern saved as an `ignore` rule; ⚖ on a lifecycle in the Signals panel compares it with the one before. Then α2's tuning pane: 🛠 Tuning in the Patterns window (pre-release builds, else ⚙ Settings → Developer) edits the settings and rules on the lines at hand, runs them again, says what changed (new, gone, joined, split) and why two patterns are apart (`pattern::explain`); ⋮ on a pattern makes a rule from it. Then α3: ➕ To library (a pattern as a library query, its states as enum signals) and the header sample pooled across chunks for contexts with few lines in each, and `nerka anonymize` (a trace with every word made up, its patterns kept, DLT as DLT): the plan is built. Built unattended (owner, 2026-11-24): the assumptions taken are listed in `patterns.md` for review (status, Decisions pending 8).

## 2026-11-23

Patterns (experimental, branch `claude/patterns`, CLI only): `nerka patterns` (message templates with their states) and `nerka compare` (patterns and state values new, gone or changed between two sets, e.g. two lifecycles), scored on LogHub-2.0's labelled samples (`core/examples/loghub_bench.rs`). The GUI for them is designed, not built: `patterns.md` (owner: not computed until asked; compare chooses its content and ignores the unwanted; a tuning pane and scoped rules for the alpha rounds), with six questions open.

Filtering before background work (owner: filtering takes precedence, above all when I/O is slow; branch `claude/nfs-first-open-1722ad`): signals, checks and plot lanes run on an idle-priority pool that waits while an open, filter or search runs. Measured over loopback NFS in the Linux VM (`features.md`). The owner's "first open over NFS slow until Reload" is not reproduced yet: questions in `status.md`.

## 2026-11-22

0.2.4 (a release, owner): text profiles and time per file as below, with a `profile` field to filter on, profile signals (read-only in the Signals panel, scoped to their profile's files, clashes said), records split per file (Records… beside DLT too); a signal's value only from an OR branch that holds; a failed lifecycle said instead of waited for; the plot window opening truly maximized, short enum states never hidden; `url` 2.5.9 (RUSTSEC-2026-0592, which failed `cargo deny` on `main` too). Before the bump: tests, clippy and fmt on Windows and in the Linux VM, the review gate `--full` (all passed but `cargo deny`, fixed by the `url` update), a 1 GiB benchmark against 0.2.3's base within noise.

Text profiles and time per file, a first slice (branch `claude/text-profiles`, not released). A profile (`NAME: CLAUSES`: `name`, `first`, `records`, `time auto|none|/REGEX/`, `zone`, `numbers`, `signal`) is chosen per text file (forced, by name, by first line, the default) and gives it a time as the file's own: by default the date-time its lines start with (owner: best effort; half the first 200 lines must have one, lines without carry the one before). Any file can be moved by an offset. A text file with a time joins DLT files and captures in one view (`proto == TEXT`) and merges with them by time. CLI `--profile`, `--offset`, `nerka open` says how each file's time is read; GUI Settings → Profiles…, Files… per file (profile, offset, how the time was read), remembered in `records`; profiles in settings bundles. The owner's decisions of the day: `text-profiles.md` → Settled (owner, 2026-11-22). Not built: the level rule, anchors, a zone per file.

## 2026-11-16

0.2.3 (a release), only a fix since 0.2.2: with a check's signal plotted, a lane built on a thread never came ("Building the plot's lanes…" for ever); a check's or lifecycle's signal now gives the same events each time. Time per file and profiles move to 0.2.4 (owner).

## 2026-11-15

0.2.2 (a release). Its changes since 0.2.1: signal options in pack queries (`signals:` with kind, scope, lifecycle, default; changed per tab, written back only on Save to pack; warnings for disagreeing options and stale entries); instances of a parameterised query as several values of its parameter; plot lanes of signals bound to a lifecycle drawn per pixel column, the state before a signal's first event shown, big lanes built off the UI thread, spinners while waiting; freezes and a GPU crash with tens of thousands of lifecycles fixed; Sort by time (was Merge by time) sorting every line of several files, and a file without lines no longer stopping it; a macOS (Apple Silicon) release archive. Before the bump the review gate passed on Windows (`--full --bench`, `KSY=1`: every query within 15 % of 0.2.1, the same counts) and in the Linux VM (checks passed; its benchmark ran while the VM was busy, the rows rerun idle matched). Profiles move to 0.2.3, after time per file (owner).

Instances reworked (owner, of five alternatives weighed): a parameter has several values in the selection's Parameters box (+ value; + on a picked query adds one), every picked query using it an instance per value (`× N` beside it); the instance rows under picks, ⊕ and the `ID(…)` command-line form are gone; presets keep `param NAME += VALUE`. Merge by time is called **Sort by time** for several files too (`query-instances.md`, `gui-decisions.md`).

Merge by time sorts every line by `@time` (owner): it kept each file's own order, and real captures whose times go back inside a file (MF4s read group by group) came out unsorted; lines of one time stay in the order of the files given (`gui-decisions.md`).

Built for 0.2.2: instances of a parameterised query (a pick's argument sets, ⊕ in the selection, a part, colour and signals each; `signals:` lines with parameters; presets and the command line), a warning when queries give one signal different options (⚠ on its row, Save to pack makes them agree), stale `signals:` entries listed as warnings and removed when the query is saved.

Instances of a parameterised query designed (owner): a pick holds argument sets, + instance adds one, instances share the query's settings (never conflict; the same values twice refused), each instance is a part of its own, signals per instance follow the pack's group names, `signals:` lines take parameters (`query-instances.md`); in 0.2.2. Signals merge across packs (no namespaces); options that disagree show a warning and the first picked query's win. A `signals:` entry for a group its query no longer captures is removed when the query is saved, with a warning in the status bar and listed in full at the top of the Library panel.

## 2026-11-14

Signal options of pack queries built (0.2.2, owner's plan): a query's `signals:` attribute gives its groups a saved signal's options (`s:enum:per(ecu1):default(idle)`), the Signals panel changes them for the tab (kind, scope, ⚙ lifecycle and default), and **Save to pack** writes them into the pack; never by itself.

Release archives for macOS on Apple Silicon from 0.2.2 (owner): `release.yml` builds `macos-aarch64` (unsigned, plain binaries, non-voting); the user guide says how to clear the download mark.

Plan after 0.2.1 (owner): signal options of pack queries next (defaults in the pack's query definition, the tab overrides them, an explicit save into the pack), then time per file, profiles (spec lines in `<config>/nerka/profiles`, switching signals on) and views of several files (text with DLTs and captures; profile and time per file in Files…; a saved view later). The v0.2.1 release page got a summary above the generated list.

0.2.1 (a release). Its changes since 0.2.0: big captures with FIBEX and many plotted signals are fast (a tab's signals collected together and kept across changes, plot lanes in core with a summary per block, built in parallel and kept per signal; MF4 and capture opens faster; several files opened at once), the window stays responsive on big captures, `nerka-gui --screenshot`, macOS built and tested in CI (non-voting) with a GUI screenshot on all three systems, Linux checked in a local VM, and the benchmark extended with signals, the plot, GUI frames and peak heap (`baseline/bench-2026-11-14.tsv`). Before the bump the review gate passed on Windows (`--full --bench`, `KSY=1`: every query within 15 % of 2026-11-09, the same counts) and in the Linux VM.

Linux in a local VirtualBox VM (owner set it up; Ubuntu 24.04, Wayland): tests pass, the GUI runs with big files; 0.2.0 against the fixes on the 3 GiB set (findings, "On Linux"): signals 7.8 → 1.65 s, a signal added 10.5 → 0.25 s, a frame of the window 90 → under 1 ms; new finding P10 (peak memory of collecting signals together). Decision 5 (trying Linux locally) closed.

CI on macOS, non-voting (owner: no Mac to check it on), and a screenshot job on Linux, Windows and macOS: `nerka-gui --screenshot PATH` saves its own window once loaded and drawn, then closes; the PNGs are artifacts. macOS release archives still open (status, decision 4).

Performance analysis on big files (owner: 2–4 GB pcap / MF4, a FIBEX of 30–50 messages, a plot of 30 signals): `review/2026-11-14-performance-findings.md`, with the generator `gen_fibex_dlt`, the harness `perf_signals` and the ignored GUI test `perf_big_plot`. Fixed on the way: an MF4 open walked the signal data's blocks from the first for every frame (3 GiB, cached: 11.2 s → 3.8 s).

The findings' fixes in their proposed order (owner: continue, measuring each step): a tab's signals built again keep the events of unchanged definitions; the plot builds lanes only when all are ready; a tab's signals collected together (`Signals::collect`, keyed by a required field value); plot lanes in core (`nerka_core::plot::lane`: built in parallel, a min / max summary for frames), kept per signal in the GUI; MF4 lookups; mapped pages brought in on every core before a reader and the index sized from its first messages; DZ blocks unpacked in parallel; several files opened at once with one progress. 30 plotted signals on 3 GiB: a repaint 182 → 12 ms, a signal added 6.9 → 0.13 s; the 1 GiB benchmark within ±9 % of 2026-11-09, the same counts; the 6 GiB outputs byte for byte the same.

## 2026-11-12

0.2.0 (a release, GitHub's Latest; the first since 0.1.0 of 2026-11-02, after four pre-releases). Its major changes since 0.1.0: lifecycles (boots and sessions per ECU or app, signals per lifecycle, `@uptime`); checks (issues and facts, overall and per lifecycle, a check feeding another, `nerka check`); protocol definitions (a Kaitai Struct subset read from captures, with rules over ports, addresses and VLANs); several files as one view (merged by time, messages of different protocols in one table, `net.*` fields, a tab's Files window; one file sorted by time); settings bundles (export, import, format upgrades); windows sharing one configuration, a tab moved to another window; the theme setting and Reload; the user guide on GitHub Pages; the review gate (build checks, fuzzing every reader, the benchmark). Before the bump the review gate passed (`--full --bench`) and every 1 GiB benchmark query was within 15 % of the 2026-11-09 baseline with the same match counts: DLT `apid == NAV AND level >= WARN` 30.6 ms (was 30.2), pcap the same 29.7 ms (30.2), text `search ERROR` 32.3 ms (32.6); the largest change `level >= WARN AND raw ~ /timeout/` on text, 35.4 ms (31.6, +12 %).

A tab's menu → **Move to window ▸** (New window, or another open window by its name and active tab) replaces Move to new window (owner: the cheaper step before dragging tabs across windows, which would be a day or two and not work on Wayland).

From the owner's use on Linux: ⚙ Settings → **Theme** (System, Light, Dark; pref `theme`; egui shows dark where the desktop doesn't say, as on the owner's Linux); a tab's menu → **Reload** reads its files again; **Sort by time** for a tab of one file that knows its times (`nerka_core::sort_by_time`, `Merged::sorted`: a stable sort, unlike Merge by time's interleave that keeps each file's order).

## 2026-11-11

`nerka-gui --lifecycle SPEC` (review 2026-11-09 R7 e; owner: `--lifecycle` only): a lifecycle for the session, as `--signal`, so the CLI's command lines with `per(NAME)` work in the GUI; options that don't parse are listed in an "Options not used" window (in a Windows release build `eprintln!` went nowhere).

0.2.0-alpha.4 (a pre-release; 0.1.0 stays GitHub's Latest): the review fixes below (R15, 11-07 R8, R16, R17, R18, R19, 11-08 R5, R11), `nerka-gui --lifecycle`, library queries named with two spaces, `=` or `;` and a `;` inside a regex or string in checks and lifecycles, the text profiles design (not built), and the documentation split: a user guide in `docs/user/` (shipped in the archives, ready for GitHub Pages) apart from the ledger in `docs/dev/`, cleaned up.

Review findings fixed on `claude/fixes-2026-11-11` (`docs/dev/review/2026-11-09-findings.md`, "Fixes"): `file` tells same-named files apart (`ecu1/trace.dlt`) and warns with what to write (R15); the window's listener serves each connection on its own thread with 2 s for a whole request (11-07 R17); a clearer column error in protocol definitions (11-08 R11); `cargo doc` clean again and checked by the gate (11-07 R19, GATE-5); sample packs in `examples/packs/` for the documented commands (11-07 R8); actions pinned by commit (11-07 R16); the repository layout in `architecture-analysis.md` (11-07 R18); protocol definitions in the gate's fuzz run (11-08 R5). 11-07 R13 stays with follow / tail mode (Windows refuses to shorten a mapped file).

Text profiles designed with the owner, not built (`text-profiles.md`; review 2026-11-09 R11, "Decisions pending" 2): a profile per pattern (records, level rule, time; other values stay signals), chosen by a forced choice remembered in `records`, the file's name, its first line, or the default; JSON has no level without a key (today it falls back to the text scan: seen); a protocol's level map is a choice; built together with adjusting a file's time (owner: a text file gets a level and a time, in any form: UTC, seconds, a date from 1970): zone, kind, an offset or an anchor, per file, for any file. Measured for it on the 1 GiB log: levels in any case cost +0–7 % where lines carry a level, 33 → 78 ms where none does; a level taken out of each line by a regex ~1 s.

Benchmark of 0.2.0-alpha.3 (`tools/bench.sh`, `KSY=1`, 5 runs, against `baseline/bench-2026-11-09.tsv`): every query within 15 %, the same match counts. Mixed views by hand (search, median of 3): `apid == NAV AND level >= WARN` on `big.dlt` 30 ms, `big.dlt big.pcap` 61 ms (open 0.65 s), with `--merge` 83 ms (open 1.2 s), `big.dlt` with `big2.pcap` read as DLT and DLTK (the mixed layout) 146 ms against 139 ms for the two apart (open 4.9 s); `raw ~ /timeout/` 300 ms, 603 ms, 656 ms and 4.82 s against 4.45 s apart (the DLT file's rows converted for the mixed layout: about 370 ms).

## 2026-11-10

0.2.0-alpha.3 (a pre-release; 0.1.0 stays GitHub's Latest, owner): review 2026-11-09's fixes. The owner's findings: every plotted lifecycle labelled (U1); checks on / off and Auto / ▶ Run per tab (U2); windows notice configuration changed elsewhere and saves merge it (U3); a kept plot changes only on Keep / Save (U5); U4 cancelled, U6 and U7 postponed. The review's: what readers skip is said (R3), `net.*` past the sender cap warns (R2), one field merge with `dlt.type` / `sens.type` for a clash (R9), several files in the CLI with `--merge` (R6), checks warn when time goes backward (11-07 R4), `nerka-gui --help` and open errors that name their file (R7), a failed filter and a panicking job said (R5, R8), CLI messages (R13). Proofs: screenshots, CLI output and tests per fix.

`status.md` split (review 2026-11-09, R4): the owner's GUI decisions to `gui-decisions.md`, built features to `features.md`, this history here; `status.md` keeps the state, pending decisions, next steps and limitations. Review 2026-11-09's fixes on `claude/fixes-2026-11-09`: `docs/dev/review/2026-11-09-findings.md`.

## Updates up to 2026-11-09

_Last update: 2026-11-09, later (review 2026-11-09's fixes: every plotted lifecycle labelled, a kept plot changes only on Keep changes / Save, a failed filter shows no lines of the one before, a background job that panics says so, `nerka-gui --help` and unknown options, an open error names its file in a window; `docs/dev/review/2026-11-09-findings.md`). Before, 2026-11-09 (0.2.0-alpha.2; captures: `net.src`, `net.dst`, `net.sport`, `net.port`, `net.vlan` fields per message, from a table of senders capped at 65,536; no memory per message; `protocol-definitions.md` → Matching. Before, 2026-11-08, later: messages of different protocols share one view, in the mixed layout: a DLT file with a capture of another protocol, or captures with different protocols turned on; text and JSON still only with their own kind. Before, 2026-11-08: 0.2.0-alpha.1 prepared: protocol definitions in `.ksy` files and matching rules for every protocol; `examples/protocols` (DLT, a sensor datagram) ship in the archives; README reworked: a Features chapter with screenshots (`docs/user/img/protocols.png`, `docs/user/img/lifecycles-checks.png`, synthetic data); a user's rule now wins a tie with a default rule (owner, review R2); review `docs/dev/review/2026-11-08-findings.md`. Before, 2026-11-07: settings bundles: export and import of packs, presets, plots, checks and signals as one `.nerka-bundle` text file, a preview with Auto, format numbers and migration steps for upgrades, `docs/dev/bundles.md`. Before, 2026-11-06: CPU on software rendering: the plot's own window repaints only when what it shows changed; a long last record scrolls to its end; only a mode picked in a box's list is remembered. Before, 2026-11-02: 0.1.0, the first release; a pack parameter may stand for a level; plot: bookmarks and cursors on one x stack their tags in rows; time signals read many more formats; the plot's menus with fields take typing. Before: JSON records: keys as fields, detected automatically; float field kind; owned field names. Before, 2026-11-01: multi-line text records: start pattern, blank lines, separator; per tab, remembered per file. Before: bookmarks anchored by offset and hash, unsure ones marked `?`; `proto` compares without case. Before: protocols: DLT moved onto a `Protocol` trait, SOME/IP and syslog in captures, mixed captures in one table. Before, 0.1.0-alpha.9: copying takes bookmark notes along; signal caches tell files apart by an id; the 0.1.0 plan from a code review. Before: bookmarks in queries and notes in the views; tweaks for 0.1.0, owner: 📈 Plot in the top bar; hovering a bookmarked line shows its name and note; a search chip removes its query when clicked; README screenshot with the library, a plot and a text search. Before, 2026-10-29: 0.1.0 prepared for going public: CI token read-only, README polished with a screenshot of synthetic data (`docs/user/img/nerka.png`), the licensing notes tidied; `--search-pick` at startup on a DLT file runs once the file is read. Before, 2026-10-28: plot: New plot is blank and unnamed; a kept plot opens in another tab with all its lanes, FIBEX arguments picked. Before: issues #7 and #8; plot: names keep their end, ✖ closes it, kept plots to switch between; a tab's Files window. Before, 2026-10-26: compressed MF4 via the unpack cache; line window scrolls and steps with ↑ / ↓. Before, 2026-10-25: owner's fixes after trying the PR: FIBEX short names name arguments; plot lanes keep a least height and scroll; the line window shows the line's own signals; ↔ Fit. Before: line window Signals section, following the selected line; bookmarks as cursors, markers, time cursors. Design in `sources-and-signals.md`)._

## Next steps as of 2026-11-09

**Checks — first slice built (2026-11-07), iterating with the owner:** `checks.md`. A check: its lines (NFD with `@signals`, or a library query), tests (exists, count, rate, gap, a sequence of then / missing steps, value; several: all or any), overall or per lifecycle, with evidence; each check is a signal `@name` other checks, filters and the plot use (📈 per check, off at first); CLI `nerka check`, GUI ✔ Checks pane. Next: marks in the view and plot, profiles.

**Settings bundles — built (2026-11-07; owner: export / import, adapting the data on breaking changes; `bundles.md`).** The owner took the recommendations: one plain-text `.nerka-bundle` file (not zip or JSON: no dependency, readable, diffable; a later layout can be a zip if bundles ever carry binary files), the **analysis setup** only (packs, presets, plots, checks, signals — not prefs, histories, usage, the records memo), and an import **preview with an Auto option** (owner: "preview and choose with auto"). Each item has a kind and a **format number** (all 1 today); a breaking change adds a migration step (`bundle::STEPS`, text to text), run on import and on the **config folder itself** at startup (GUI and CLI: a `format` file in `<config>/nerka`; a backup bundle in `backups/` before an upgrade). Import: each item new / same / different / invalid; Auto adds new ones and keeps both where they differ (theirs `NAME_imported`), so nothing is overwritten; taking theirs backs up mine first. Core `nerka_core::bundle`, CLI `nerka export` / `nerka import`, GUI ⚙ Settings → Settings bundle (Export…: a checkbox per item; Import…: the plan, a choice per row, Auto, Import). Not yet: prefs or histories in a bundle, dropping a bundle on the window.

**Next (owner, 2026-11-06): lifecycles, then checks.** **Lifecycles built (2026-11-07), reworked the same day after the owner tried v1:** one lifecycle per entity (`lines QUERY`; v1's key over all ECUs and its `@uptime` signal are gone: `reset uptime` is the uptime of its own lines), library queries in any query of a lifecycle (`{pack.query param=value}`, kept by name), a signal bound with `per(NAME)` only resets (its query decides its lines), and a form with checkboxes, 📚 / drag from the Library and a Preview instead of typed clauses. Core, CLI (`nerka lifecycles`, `--lifecycle`), GUI (Signals panel, plot and log view boundaries). Saved signals and lifecycles can be switched off (kept, not computed; owner, 2026-11-07); a lifecycle that can't be found says why in the panel. Details and what isn't built: `lifecycles.md`. Then checks (known-issue signatures scoped to lifecycles), the agent-friendly CLI and an MCP server. 0.2's work is on main (PR #15 merged); the version stays 0.1.0 for now (owner).

**0.2 (owner, 2026-11-06): what doesn't need a core session first, then the session and merging files by time.** crates.io publishing is dropped for now (no need yet; `claude/crates` stays unmerged). Runtime field names and the `F64` kind already exist (JSON); what is left of "Split `LogSource`" is a `bool` / `time` field kind and the trait's shape, which go with the plugin boundary.

- **Built (2026-11-06):** query notes (`##` lines in packs), a search box, a Most used list (per-user counts) in the Library, and the **Require (AND)** role in the Selection (`search-manager.md` → "After 0.1.0"). **Files that know their times open in the order they start** (`open_many_by_time`): several DLT files or captures in one tab are sorted by their first time (ties keep their order); when any file has no time (text) the given order stays, and an order set by hand in the Files window is kept.
- **CLI time filtering** already works: `@time` on DLT / captures, and a `--signal 'NAME:time=/REGEX/'` on text. Shorter forms (`--from` / `--to`, a detected `@time` for text logs) only if wanted.
- **Core session — built (2026-11-06):** `core/src/session.rs`. A `Session` holds a view's filter, search and colour queries with one `QueryContext` (signals, bookmarks), knows which results are out of date and hands out `Task`s; the GUI runs them, a thread per stage, and gives the outcome back (`finish`, by ticket: an overtaken task is ignored). Order: the filter, then the search and the colours over its result. Bookmarks and signals re-run only what uses them, with the query that ran (not a box's edited text); signals now recompile the filter that ran too (before: the Filter box's text), and the colours follow both. A query whose signal is gone is dropped with an error. The tab keeps the display side (names, colours, highlighters) and one job per stage. Not moved yet: building queries from the boxes (`read_box`, still in `ui/src/main.rs`), signal collection for the panel, and the CLI (one-shot, it doesn't need one).
- **Merging files by time — built (2026-11-06):** a tab's menu → **Merge by time** (tabs of several files; owner, 2026-11-06: remembered, the last choice is the default for new tabs of several files: `prefs` `merge_by_time`). `core/src/input/merged.rs`: `Merged`, a `Concat` read in the order of its lines' times (a k-way merge; a line without a time goes with the one before it in its file; each file keeps its own order where its times go back; ties: the file given first). `open_merged_by_time`; files that don't all know their times (text) stay one after another, and the status says so. The engine scans the concatenation on its fast path and maps the hits (`LogSource::reordered`, `Filter::uses_rows`); queries with signals or `bookmark` run on the rows. **Signal states follow the rows across files** (a value from file A holds on B's lines after it), unlike one file after another, where a state isn't carried into the next file. Bookmarks stay in each file's sidecar on its own lines (`Bookmarks::remapped`). Cost (2 × 256 MiB DLT, 6.25 M messages, release): open 290 ms (concatenated 137 ms); `apid == NAV AND level >= WARN` 23 ms (18 ms), `level >= ERROR AND raw ~ /timeout/` 43 ms (34 ms); 16 B per line more (+96 MiB). The engine change costs nothing measurable elsewhere (512 MiB text and DLT, before / after: `search ERROR` 17–19 / 17–19 ms, `level >= WARN AND raw ~ /timeout/` 17–22 / 19 ms, DLT `apid == NAV AND level >= WARN` 16 / 16 ms). Not yet: text logs with a `time` signal (only sources that know their times: DLT, captures), merging in the CLI, keeping the current line's file and line when switching.

**0.1.0 (owner, 2026-11-01): the non-minor findings of a code review** (plugins, more protocols, multi-row records). Scope and order to settle with the owner:

- **Bookmarks anchored by content, not row number — built (2026-11-01, the owner took the recommendations).** A source gives each line an `Anchor` (`LogSource::anchor`: the byte offset the line starts at in its file, none if its bytes aren't contiguous there, e.g. a reassembled datagram or a syslog copy; and an FNV-1a hash of its first 64 bytes) and finds lines by offset in one pass (`lines_at`). The sidecar gets a 4th column `@<offset>:<hash>` (`@-:<hash>` without an offset); older sidecars load as they are (rows), and older nerka versions would show the column as part of the name (0.x: formats can change). Loading (`Bookmarks::resolve`) puts each bookmark on the line at its offset if the hash matches, else on the nearest line with that hash within 5,000 rows of its old one; one that isn't found **stays on its old row, unsure** (owner: not dropped, no "lost" list): `?` after its name in the Bookmarks panel (hover explains), the views' notes and hover, and the CLI's `marks`; it keeps the anchor it was saved with until its name or note is edited (then it is sure on that line). Content hash only, no file size or time (owner). A view of several files resolves each file against its own source.
- **A core session.** What runs again when the bookmarks, signals or filter change lives in `ui/src/main.rs` (5,300 lines; `Tab` 46 fields): move it into a core `Session` / view model with one `QueryContext` (schema, signals, bookmarks) instead of a `with_*` pass per feature, so the CLI and plugins share it.
- **Split `LogSource`.** About 20 methods, some format-specific (`argument` for FIBEX, the text fast path's `contiguous` / `line_start` / `line_of_offset`), fields fetched per line through the trait, field names `&'static str`. Proposed: a small rows trait plus optional capabilities; runtime field names; more field kinds (float, bool, time) for JSON.
- **Protocols as decoders — built (2026-11-01, owner: "DLT just another protocol", proved with real ones: SOME/IP and syslog both; one table with shared columns for mixed captures).** `core/src/input/proto/`: a `Protocol` trait (`split` a datagram into messages, `render` / `detail` the columns after `time`, `field`, `level`, `argument`; `delimited` says whether a message carries its own length) and one source for every container, `Records` (an index of `Framed` entries, 16 B: offset, side-buffer bit, 11-bit channel, 4-bit protocol, time; a `.dlt` file keeps its 8 B offsets and reads time and ECU from each storage header). `DltFile` is `Records` (type alias). The capture router maps UDP destination ports to protocols (`CaptureOptions`: `dlt_udp_ports` 3490, `someip_udp_ports` 30490, `syslog_udp_ports` 514; CLI `--someip-port`, `--syslog-port`; GUI ⚙ → Captures: UDP ports; a port listed twice goes to the first). One protocol in a source: its own columns and fields plus `proto`. Several: columns `time`, `proto`, `info` (the protocol's columns before its payload, in one cell), `payload`, and every protocol's fields (a field of the same name and kind is one field: `payload`; a name two protocols give different kinds is a field of each, `dlt.type` and `sens.type`, in a capture and in a view of several files alike, and a plain `type` there says which to write: review 2026-11-09 R9, `input/schema.rs`); a message's missing fields only satisfy `!=` / `!~`. `proto` is a name field (`FieldKind::Name`): `==` / `!=` ignore case, so `proto == syslog`, `SYSLOG` and `Syslog` are the same (owner, 2026-11-01). **SOME/IP** (`proto/someip.rs`): headers only (service, method, client, session, iface, type, rc, len; payload as hex; `SD` marked; level Error for ERROR types or a return code other than E_OK, else Info); no TCP, no SOME/IP-TP reassembly, payloads not decoded (FIBEX / ARXML later). **Syslog** (`proto/syslog.rs`): RFC 5424 and RFC 3164 over UDP (facility, severity as the level, host, app, pid, msgid, the message's own stamp); not delimited, so the capture keeps each message behind its length in the side buffer. Still DLT-specific: MF4 `DLT_Frame` groups; FIBEX applies to the DLT protocol; `open_with` still sniffs by if / else (a registry when a container needs one).
- **Multi-row records — text records built (2026-11-01; the owner took the recommendations: one row per record first, taller rows later; the split auto-detected or chosen per tab and remembered per file; JSON Lines and pretty JSON with `a.b.c` keys and arrays as text; text records before JSON).** `core/src/input/records.rs`: `RecordFile`, a text file read as records by a `RecordSplit`: `start=/REGEX/` (a line matching it at its start begins a record; lines before the first are a record too), `blank` (blank lines separate records), `sep=/REGEX/` (matching lines separate them, in neither) or `lines`. One pass at open (16 B per record: start and end); a row's bytes are the record's, line breaks included, so a regex can span its lines and the buffer scan still works (the engine now verifies a hit that starts before its row: text between records belongs to none). The level is detected from the record's start. Views draw a record's line breaks as `⏎` (one character each, so selections keep their columns); copying and the line window keep the breaks. Bookmarks move between the line and record views of a file (`LogSource::line_holding`; anchors hash a line's or record's first line only, `Anchor::of_text`). CLI `--records SPEC`; GUI: a tab's menu → Records… (text tabs), remembered per file in `<config>/nerka/records`. **JSON records — built (2026-11-02):** `RecordSplit::Json` (`core/src/input/json.rs`, an own reader, no dependency): each top-level value is a record (JSON Lines, objects one after another; text that isn't a value is skipped to the next line), or each element if the file is one array (pretty JSON). Keys are fields: every key path with a value in any record (read at open in parallel chunks: security event logs bring new keys with each kind of event), lower case, nested keys joined by `.` (`ctx.user`; a key that holds a dot, zeek's `id.orig_h`, is one key), typed by what they hold (whole numbers `U64`, other numbers `F64`, the rest text; arrays and objects as their text; a key holding numbers and text is text); names NFD can't write aren't fields. **Names that clash (owner, 2026-11-02):** a key named like one of NFD's own fields is `json.raw` / `json.level` / `json.bookmark`; any key may also be written `json.<key>`, and NFD's own `nfd.raw` / `nfd.level` / `nfd.bookmark`. Only in a clash is the plain name an error ("'raw' is ambiguous here: write nfd.raw (the line's text) or json.raw (the record's key)", at the word); `level` never clashes (the level key is the row's level; `json.level` its text). **Line window (owner):** a Fields checkbox lists every field of the line with its value and kind, for any source (DLT, captures, JSON); off keeps the slim view. The Open dialog lists `.json` / `.jsonl` / `.ndjson`. A `level` / `severity` / `lvl` / `loglevel` key is the row's level (names, or bunyan / pino numbers 10–60). Field names are owned now (`FieldDef::new` / `FieldDef::owned`), and NFD has a float kind (`FieldKind::F64`). **Automatic** by default: a file whose start is a JSON object (or an array of them; `[INFO] …` stays text) is read as JSON unless the tab or `--records` says otherwise; the Records window has Automatic and JSON, and remembering "lines" turns detection off for a file. Benchmark (256 MiB JSON Lines, 1.8 M records, release): open 0.22 s; `level >= ERROR` 16 ms, `status >= 500` 24 ms, `ctx.user == carol AND latency > 45` 21 ms, `msg ~ /timeout/` 20–32 ms, `search timeout` 8 ms. Not yet: concat of JSON files with other keys (refused as another kind). **Folding (built 2026-11-02, owner: "foldable entries"):** a record of several lines is folded by default: its first line and a dim `▸ +N lines`; unfolded, a row per line (`▾` after the first). Click the marker, or → / ← on the selected record (elsewhere they scroll sideways); a tab's menu → Unfold all records / Fold all records (main view and hits). Selections, search highlights and copy work over the whole record (columns count it whole, a line break as one; copy keeps the breaks); an unfolded record shows up to 64 KiB, 500 lines. A folded record shows the rest of itself after the marker, its lines trimmed and joined, dimmed (a pretty JSON record's first line is only `{`); where a search or highlight matches further on, that part is shown (after a `…`) and highlighted (owner, 2026-11-02). The wheel scrolls an unfolded record a line at a time (`ViewState::skip`), the row's number on its first line in view; the view scrolls down until the last row's last line is at the bottom (bug, owner, 2026-11-06: a last record longer than the view jumped back when scrolled into, so its end never showed). **Fixed (owner, 2026-11-06: scrolling with one record unfolded was off):** a click on a line of an unfolded record scrolled into put the view back at the record's first line (a selection change on the top row reset `skip`; now only keys do); the scrollbar thumb moves through an unfolded record (its position counts the share of its lines scrolled past). **Top bar (owner, 2026-11-02):** lines, size, what the tab is read as (`LogSource::format`: `text`, `JSON`, `text records (start=/…/)`, `DLT file`, `pcap: DLT + SOMEIP`); the hover has the index memory of the tab and of all tabs (a RAM figure was tried and dropped, owner: it doesn't tell much). **Search hits and the main view (bug, owner, 2026-11-02):** the main view follows the hits pane only when its selection moves (a click, the keys); before, the focused hits pane pulled it back to its hit, so a click in the main view after one on a hit jumped back. `view.rs`: the layout is slots (a note, or line k of a row), the same mechanism as note rows.
- **Transform sources** (script output, awk-style records): materialised into a file and opened as text, with a row → original-row map so jumps and bookmarks go back to the source.
- **Plugin boundary at decode / index time**, not per line: a plugin fills stores the core owns (row offsets, columnar fields, rendered text) and the core keeps all querying. In-tree crates behind features first, built as if they were external; the ABI (WASM or C) after.


1. Owner runs `cargo run --release -p nerka-core --example probe_capture -- <files>` on own or publicly available pcap / pcapng / MF4 captures and shares the report (structure only, no payload or addresses); it decides the pcap dependencies (own reader + `etherparse` proposed) and the MF4 approach. Plan agreed: DLT is extracted into a temporary `.dlt` (cleaned up on tab close and at startup), shown under the capture's name.
2. GUI: single instance, move a tab to a new window, named windows and several files in one view (concatenated) are done (2026-10-20). Merging files by time is built (2026-11-06, above: files that know their times). Parked: backsync from the box text into the selection (needs a more interactive design).
3. Owner tries the DLT table in daily use (own or public logs); settle the open DLT questions below.
4. **Search manager** POC: all five steps are built; the owner tries it and answers the GUI choices 7–12 in `search-manager.md` → "POC status".
5. Releases: `v0.1.0-alpha.1` (2026-10-18), `v0.1.0-alpha.2` (2026-10-20: Auto / Text / NFD modes, presets, line colours following the selection, chip row, long-line window, search history), `v0.1.0-alpha.3` (2026-10-20) and `v0.1.0-alpha.4` (2026-10-24: issues #2 and #16, one stable colour per selected query, refreshed README; the first release built in the new repo) are tagged.

Text-log benchmark on Windows (1 GiB, 12M lines, release): index ~90 ms, `search ERROR` ~30 ms, `level >= ERROR` ~31 ms, `level >= WARN AND raw ~ /timeout/` ~30 ms, `search -v ERROR` ~100 ms.
