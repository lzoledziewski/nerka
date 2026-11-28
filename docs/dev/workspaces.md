# Saved sessions (workspaces) — design, not built

A window that comes back as it was: closed and reopened, or kept under a
name for a ticket and handed over with its logs. Brainstormed with the
owner on 2026-11-29; the shape below is settled, the open
points at the end are not. In the code it is a **workspace**
(`core::session` is the query engine's); the name in the UI is open.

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

- **What the tab shows is in the session; saved things by name**
  (a tab's preset or plot may have no name). A tab's selection
  and plot are stored inline whether or not they came from a named preset
  or kept plot; the name is kept beside them, so the tab still shows it
  and **Update 'name'** still works, and the tab comes back as it was
  even if the named one changed since. What is defined elsewhere and
  saved (checks, lifecycles, signals, pack queries) stays a name, as in
  presets; one no longer saved is said in the status line. What a tab
  uses that was never saved (a `--check`, `--signal` or `--lifecycle`
  for the session, a plot kept for the session) is stored inline.
  Copying the saved ones too (a "freeze", or a bundle export with it)
  comes later.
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

## Open

- **The name in the UI:** session, workspace, case.
- **Big or packed files:** reopen every tab, or the front one and the
  others when clicked; ask first above some count?
- **A named one's changes:** kept on close as a recent one is, or only on
  Save (safer for a handed-over ticket).
