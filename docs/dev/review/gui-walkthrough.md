# GUI walk-through

A person's first hour with `nerka-gui`, played by an agent that drives the
real window: it clicks, types, scrolls and reads a screenshot after each
step. Screenshots alone (`--screenshot`, `tools/screenshot.ps1`) show a
state; this shows what it takes to get there. It feeds HUX-1, HUX-3,
HUX-4, HUX-5 and HUX-8 of `checklist.md`.

**Who runs it:** the lead of a cycle review, after the reviewer agents
(`reviewers.md`) have reported, or on its own when the owner asks for a
GUI walk-through. Only the main session can drive the screen (computer
use); subagents can't. Written for Windows; on Linux the same tasks
apply on a desktop the agent can see (a VM), with `XDG_CONFIG_HOME` and
`XDG_CACHE_HOME` in place of `APPDATA` and `LOCALAPPDATA`.

## Set up

1. **A window of its own, settings of its own.** Start the worktree's
   debug build with a fresh configuration in the scratch folder, so the
   owner's settings, packs and open windows are never touched and no file
   is handed to the owner's window (the instance files live in the
   configuration):

   ```bash
   S=$(cygpath -w <scratch>/gui)
   APPDATA="$S\\appdata" LOCALAPPDATA="$S\\local" \
     target/debug/nerka-gui.exe --new-window --name review <scratch>/demo.dlt
   ```

   Run it in the background. It starts as a first-time user sees it:
   default settings, an empty library. A later task adds the pack.
2. **The trace:** `cargo run -p nerka-core --example gen_demo --
   <scratch>/demo.dlt` (synthetic; the pack is `examples/packs/demo.nerka-pack`).
3. **Access:** computer use's `request_access` for the nerka window only,
   named by the exe's full path (`D:\…\target\debug\nerka-gui.exe`; a dev
   build has no Start menu name), again after each restart. Never type
   into another window; don't close or move the owner's nerka windows
   (CLAUDE.md, `gui-decisions.md`). If the exe is locked by one of them,
   build with `--target-dir target/review-gui`.
4. **The screen:** ask the owner to put the Claude window on another
   screen first. Where it overlaps nerka's, clicks there never reach
   nerka, and a widget that "doesn't respond" is a false finding. Before
   calling anything unresponsive, try it again elsewhere on the screen.
   `type` may go through the clipboard, so the owner's clipboard is
   overwritten.
5. **What a user knows:** `docs/user/getting-started.md` and
   `docs/user/gui.md`, read once before you start, as a new user would.
   Judge the window against them and against `gui-decisions.md`, which
   holds the owner's choices (keeping them is HUX-3; a choice you'd make
   differently is not a finding).

## Tasks

Do each as a user would, with the mouse first and then once with the keys
alone (`gui.md`, "Keys"). Take a screenshot after each step; keep the ones
a finding rests on in `<scratch>/gui/shots/`.

1. **First look.** What is this file, how big, what was not read (⚠)?
   Can you tell without the docs?
2. **Filter.** Show ECU1's errors and warnings. Then type a query with a
   mistake in it (a field that doesn't exist, a bad regex, a `ż` before
   the error): does the preview line and the error say what is wrong and
   what would work? Clear, and bring the filter back with ↑.
3. **Search inside it.** Find the shutdowns among the kept lines; walk
   the hits with `n` / `N` and the hits pane; from a line of the main view
   back to its hit (right-click → Show in search results).
4. **A line.** Open the whole line (Enter), copy the message, close it.
5. **Bookmarks.** Bookmark the crash with a note (`m`), jump between
   bookmarks (`b` / `B`), find it in the panel.
6. **Library.** Restart with `--pack examples/packs/demo.nerka-pack`
   (same configuration folder). Include the pack's errors query, refine it,
   search with another one, colour the lines of one.
7. **Plot.** Plot the speed and the temperature (📈 Signals), click a
   point to go to its line, place time cursors, zoom in far and scroll.
8. **Patterns.** Open 🧩 Patterns, find a rare message, go to its lines.
9. **Several files.** Restart with two generated files (`gen_dlt`, small)
   as one view, then merged (the tab's menu → **Sort by time**): can you
   tell which line is from which file?
10. **Small and dark.** Make the window small (1024 × 600); switch the
    theme to Dark (⚙ Settings; this configuration is the scratch one).

Stop a task after a few tries that get nowhere: being stuck is the finding.

## What to look for

At each step, by Nielsen's heuristics as they apply here:
- **Status:** a long job shows progress and can be cancelled; the window
  says what it is doing and what it dropped (HUX-8).
- **Words:** the same words as `docs/user/` (HUX-5): filter, search,
  query, pack, signal, lifecycle, check, pattern.
- **Errors:** said where they happen, with what would work (HUX-1); never
  only in the status line, never cut off.
- **Control:** a way back from every step (Esc, Clear, ↑, close); nothing
  runs that wasn't asked for (the owner's rule: Enter only).
- **Recognition:** what can be done is visible or one menu away; a key
  that works is shown in a tooltip or menu.
- **Layout:** text cut off, a control off-screen or under another, a
  scrollbar missing, focus lost after a click (HUX-4).

## Report

In the findings file, under "GUI walk-through", with the build and the
window size:

| Task | Step | What I did | What I saw | What I expected (from the docs) | Screenshot | Item | Sev |

Then the tasks finished, given up (and where), and the steps that needed
the docs. Known limitations in `status.md` and the open GitHub issues
aren't new findings; a finding that one has grown is.
