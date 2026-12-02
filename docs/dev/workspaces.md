# Saved sessions (workspaces) — step 1 built

A window that comes back as it was: closed and reopened, or kept under a
name for a ticket and handed over with its logs. Brainstormed with the
owner on 2026-11-29; the shape below is settled, the open
points at the end are not. In the code it is a **workspace**
(`core::session` is the query engine's). Step 1, recent sessions, is
built (2026-11-29, below); named ones and the CLI are not.

## What it is for

- **Close and come back:** yesterday's window with every tab as it was.
- **A ticket:** "TICKET-123" keeps its traces, filters, checks,
  lifecycles, bookmarks and a note, and is switched to and from.
- **Handing over:** the ticket's folder, zipped, opens the same for a
  colleague.
- **Agents:** "open TICKET-123 and summarise it" through the same file.

## Settled (2026-11-29)

- **Two levels, one format.** *Recent*: closing a window keeps it in a
  list of the last 10–20 (**Open recent ▸** under Open and on the empty
  start screen: files, tabs, when; `nerka-gui --restore` the last one).
  *Named*: **Save session as… "TICKET-123"**, the name in the title,
  listed pinned above the recent ones. A named one is a recent one with a
  name.
- **One per window.** Open recent in a window with tabs opens a new one.
- **What it holds** (mostly what exists, referenced):

  | for | what | how |
  |---|---|---|
  | the window | tab order, the front tab, panels open | in the file |
  | a tab | its files, Sort by time | paths |
  | | picks, parameters, Filter and Search text, checks and lifecycles on | inline, as a preset (`core/src/preset.rs`, its format and code); the preset's name too when one was used |
  | | current line, columns, filter mode | in the file |
  | | the plot | inline, its lanes; the kept plot's name too when it has one |
  | a file | split, profile, offset, an agent's signals | already remembered per file (`core/src/saved.rs`) |
  | | bookmarks | already in `<log>.nerka-marks` |
  | the ticket | an id or link, a note | new: text |

- **A session is built on presets: per tab, an anonymous preset and a
  plot** (owner, 2026-11-29). A tab's selection and plot are stored
  inline whether or not they came from a named preset or kept plot (one
  may have no name); the name is kept beside them, so the tab still shows
  it and **Update 'name'** still works, and the tab comes back as it was
  even if the named one changed since. **Checks, lifecycles and signals
  are names only**, as in presets (the preset's `checks` / `lifecycles`,
  the plot's lanes): they live in the saved config, and reopening uses
  them as saved then; one no longer saved is said in the status line. A
  `--check`, `--signal` or `--lifecycle` given for one window isn't kept
  (the first build wrote them out; such lines are now skipped). Plain
  signals' on / off isn't kept: presets don't carry it either. Copying
  the saved ones too (a "freeze", or a bundle export with it) comes later.
- **Where:** recent ones in `<local>/nerka/recent` (this machine's paths,
  never in a bundle); named ones in `<config>/nerka/sessions/` or next to
  the logs (`TICKET-123/ticket.nerka-session`, paths relative to it, so
  the folder is what is shared), by default next to them when the files
  share a folder.
- **A file that is gone:** an error naming it; the rest opens. No
  Locate… button.
- **A new saved format:** its own bundle kind and a version in `format`
  from the start (`bundles.md`).
- **Order:** (1) recent: kept on close, Open recent, `--restore`;
  (2) named, the ticket note, next to the logs; (3) the CLI and agents:
  `nerka summary --session NAME` (each tab's checks and lifecycles, as
  `--preset`), `nerka open --json --session`, an MCP tool listing and
  opening them, an agent's findings in the note; freeze or export.

## Built: step 1, recent sessions (2026-11-29)

- `core/src/workspace.rs`: the format (`nerka-session 1`, the grammar in
  its doc; a tab's preset and plot as `preset:` / `plot:` lines of their
  own formats), `recent_dir()` (`nerka_core::state_dir()`:
  `%LOCALAPPDATA%\nerka`, `$XDG_STATE_HOME/nerka`), `recent()`,
  `keep_recent()` (the newest first; one per set of tabs' files; the one
  the window was restored from replaced; at most 15).
- `ui/src/recent.rs`: `App::workspace` / `App::restore`; kept in
  `logic()` when the root viewport is asked to close (not for
  `--screenshot`, not without tabs; a killed process keeps nothing);
  **🕘 Recent** next to 📂 Open… and in a window without tabs (one picked
  opens here without tabs, else in a new window with `--session FILE`);
  `nerka-gui --restore`, `--session FILE`.
- **Since (2026-11-29 to 12-01):** a tab is an anonymous preset and plot,
  checks, lifecycles and signals by name only (above); the plot shown is
  the window's (`show plot`; owner, 2026-11-30); a tab's line is saved as
  its file and that file's own line (`at K N`), found by path once the
  files are read and centred (review R4); a one-file tab sorted by time is
  sorted again; the recent folder is private on Unix (R10); errors at
  their line (R13). Older files still read (`line N`, `show-plot`,
  `check` / `signal` skipped).
- **Open, to confirm:** the UI says *session* (the
  owner's word) and **🕘 Recent**; every tab reopens at once; the window's
  name is kept (`name`), used when the window has none; columns and the
  filter mode beyond the preset's box tags are not kept; no bundle kind
  yet (recent ones are this machine's; it comes with named ones).

## Open

- **The name in the UI:** session for now (step 1); workspace, case.
- **Big or packed files:** every tab reopens at once (step 1); the front
  one first and the others when clicked, or ask above some count?
- **A named one's changes:** kept on close as a recent one is, or only on
  Save (safer for a handed-over ticket).
