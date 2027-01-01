# History

What each release changed, newest first; the next release, with its
pre-releases, is on top until it is out. A sentence or two per change: the details are
in `features.md`, `gui-decisions.md` and the design docs.

## Next release (in progress)

- Signals' values in the main view and the search results: picked in their
  right-click menu (**Show signals**) or with the Signals panel's **log**
  boxes, on a row above each line that
  carries them, with what they were before a change, and in copied lines.
- The line window's `was` follows a signal's lifecycle and default.
- The Signals panel shows long names whole where it has the room (they were
  cut at 32 characters), and cuts the others so that they stay different. Its FIBEX part no longer
  covers the lifecycles: it has the room the list leaves.

## 0.5.0 (2026-12-19; alpha.1 2026-12-13, alpha.2 2026-12-17, alpha.3 2026-12-18)

- Captures read TCP streams, DoIP / UDS (a shipped definition, requests
  paired with their answers) and SOME/IP service discovery and TP
  (`tcp-and-diagnostics.md`).
- NFD's `window(FROM, TO, X)`: a time window by its two ends, signed
  offsets from the line (`window(-10s, -5s, X)`); `before`, `after` and
  `around` stay.
- DLT's level column is called `level` (it was `type`, though it showed
  the level), empty on messages that aren't log messages; the `type`
  field is unchanged. The line window's Fields list `level` first, in
  every format.
- Capture rules name their transport (`udp=3490`, `tcp=13400`); a UDP
  datagram no rule matches by its destination is matched by its source
  port (a reply from a known port); Ethernet frames that aren't IP reach
  definitions by EtherType (`eth=0x88F7`, `net.ethertype`, MAC addresses
  as `net.src` / `net.dst`; `capture-rules.md`). Rules fit their
  protocol: one naming a transport or Ethernet its protocol doesn't read
  is an error; Settings shows what each reads, the layer a choice of
  those.
- NFD's `first(X)` and `first(X, LIFECYCLE)`: the first line a query
  keeps in each file of the view, or in each run of a lifecycle.
- Auto mode reads a lower-case `and`, `or`, `not` next to a query part
  as an operator (`level >= ERROR and apid == NAV`); between plain words
  they stay part of the phrase (`error and timeout`).
- 802.3 frames (a length instead of an EtherType) reach definitions by
  their LLC header: `eth=llc`, `sap=0x42`; `net.transport == LLC`,
  `net.ethertype` their length, `net.sap` their DSAP; SNAP with OUI 0 is
  read as the EtherType it carries.
- DoIP's message text is the field `payload` (was `data`), as every
  protocol's, so `payload ~ …` finds DoIP lines in a capture of several
  protocols too.
- Signals take an advanced value, `value(EXPR)`, in place of a group's
  capture: constants, groups, arithmetic, comparisons, `if(C, A, B)`,
  other signals' states and their own (a counter); without a query, worked out on the
  events of the signals it reads, and not usable in filters
  (`signal-values.md`). Library queries give a signal values of their
  own (the query editor's Signals): `started` sets `@active` to 1,
  `stopped` to 0.
- A zone after a time is read only when attached or written `+HHMM` /
  `+HH:MM` after a space (a word such as `-1 retries` moved the line);
  queries are nested at most 128 deep, values 64.
- Signals in a view sorted by time run as one timeline across its files
  (owner); files one after another still start afresh.
- Review: `review/2026-12-19-findings.md`.

## 0.4.1-alpha.1 (2026-12-12, pre-release)

- One command line for `nerka` and `nerka-gui`: the shared options defined
  once in core, `-q` the filter in both, library picks by `--pick`
  (`features.md` → "Command line"); a filter given at start wins over the
  picks'.
- Signals know how long a state lasts: `@x.elapsed` / `@x.remaining`, from
  the value's last change; a lifecycle's from its start to its last own
  line.

## 0.4.0 (2026-12-03)

- `nerka summary`; the CLI uses nerka-gui's saved settings (`--no-saved`)
  and shows times as it does, local by default (`--utc`, `--keep-order`).
- Presets name their tab's checks, lifecycles and signals, which are
  switched per tab. Presets saved by 0.4.0 aren't read by 0.3.1.
- Recent sessions: a window kept on close, 🕘 Recent, `nerka-gui
  --restore` / `--session FILE`, built on presets (`workspaces.md`; named
  sessions not built).
- The plot is shown or hidden per window, each tab keeping its lanes.
- In a view of several files, a row's `raw` is its file's own (a text line
  beside a DLT, a DLT or capture row); the mixed row is for display.
- Reviews: `review/2026-11-28-findings.md`, `review/2026-11-29-findings.md`.

## 0.3.1 (2026-11-27)

- `around(10s, -5s, X)`: a window apart from the line.
- Agents define signals (MCP `add_signal`, `remove_signal`) and read
  checks (MCP `checks`, `check --json`).
- Patterns: the rule `prefix /REGEX/`, chunks of 256 K lines, non-verbose
  DLT grouped by message id, tuning rules scoped to the file's kind.

## 0.3.0 (2026-11-26; pre-releases alpha.1 and alpha.2, 2026-11-24)

- Patterns, experimental (`patterns.md`): `nerka patterns`, `nerka
  compare`, the Patterns window, Compare, the tuning pane, ➕ To library,
  the pattern configuration, `nerka anonymize`.
- AI preparation (`ai.md`): the CLI for agents (`--json`, `help agent`,
  `marks`), `nerka mcp` on the user's window, the 🤖 AI terminal; an
  agent's bookmarks are annotations, accepted into regular ones.
- Lifecycles' `uptime QUERY`; `before` / `after` / `around` in NFD and
  `filter --before / --after`.
- Records' `end=` and lines outside records (`records.md`); logfmt's
  `time=`.
- Filtering before background work: signals, checks and plot lanes wait
  while an open, filter or search runs.

## 0.2.4 (2026-11-22)

- Text profiles and time per file (`text-profiles.md`): a profile per text
  file (records, time, signals), an offset per file, text merged by time
  with DLT and captures.

## 0.2.3 (2026-11-16)

- Plotted check signals: a lane built on a thread arrives.

## 0.2.2 (2026-11-15)

- Signal options in pack queries (`signals:`), Save to pack.
- Instances of a parameterised query as values of its parameter
  (`query-instances.md`).
- Lifecycle lanes drawn per pixel column, off the UI thread; Sort by time
  sorting every line of several files.
- A release archive for macOS on Apple Silicon.

## 0.2.1 (2026-11-14)

- Big captures with FIBEX and many plotted signals fast
  (`review/2026-11-14-performance-findings.md`).
- `nerka-gui --screenshot`; macOS in CI (non-voting); Linux checked in a
  local VM.

## 0.2.0 (2026-11-12; pre-releases alpha.1–4, 2026-11-08 to 11-11)

- Lifecycles (`lifecycles.md`) and checks (`checks.md`).
- Protocol definitions (`.ksy`) with matching rules over ports, addresses
  and VLANs; `net.*` fields per message (`protocol-definitions.md`).
- Several files as one view: merged by time, messages of different
  protocols in one table, a tab's Files window, Sort by time.
- Settings bundles (`bundles.md`).
- The core session (`core/src/session.rs`); query notes, the Library's
  search and Most used, the Require (AND) role.
- Windows sharing one configuration, a tab's Move to window ▸, Theme,
  Reload, `nerka-gui --lifecycle`.
- The user guide (`docs/user/`, GitHub Pages) apart from this ledger; the
  review gate (`docs/dev/review/`).

## 0.1.0 (2026-11-02; pre-releases from 2026-10-18)

- DLT files in a table view; DLT in pcap / pcapng and MF4 (compressed
  too); FIBEX for non-verbose DLT.
- Protocols as decoders: DLT, SOME/IP and syslog in captures, one table.
- Signals and the plot (`sources-and-signals.md`); the search manager
  (`search-manager.md`, `search-modes.md`).
- Bookmarks anchored by content; multi-line text records, JSON records,
  folded records.
- Single instance, windows, several files in one view.
