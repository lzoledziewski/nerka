---
title: "Settings and where things are kept"
description: "nerka's settings and where it keeps them: time zones, capture protocols and UDP ports, the MF4 unpack cache, the configuration folder and several windows."
---

# Settings and where things are kept

⚙ **Settings** (`Ctrl+,`) holds what applies to every tab:

- **Theme:** System (the default), Light or Dark. Where the desktop doesn't
  say which it uses (many Linux desktops), System is dark.
- **Times:** show local time (the GUI's default) or UTC; read an MF4 start
  time marked as local in this computer's zone.
- **Protocols:** which protocols are read in captures, and which datagrams
  are each one's (rules by port, range, address, VLAN; the most specific
  wins); load your [protocol definitions](protocol-definitions.md). A tab's
  **Files…** turns protocols on or off per capture.
- **Text files → Profiles…:** how text files are read, one
  [profile](formats.md#profiles) per line, checked as you type; **Save**
  applies to files opened from then on (a tab's **Reload** reads its files
  again).
- **Compressed MF4:** the unpack cache's size limit, its use, **Clear**.
- **Reload configuration:** read packs, presets, plots, checks, signals,
  profiles and preferences again (after editing a file by hand, or after
  another window changed them).

Each tab's menu has **Records…** (how its text files are split into rows),
**Files…** (its files, their order, protocols; for each file the
[profile](formats.md#profiles) it is read with, an
[offset](formats.md#a-files-offset) for its times, and how its time was
read), **Reload**, and **Sort by time** (its files' lines in time order,
one file or several).

## Where things are kept

Nothing is stored in the cloud. Your configuration folder is
`%APPDATA%\nerka\` on Windows, `~/.config/nerka/` on Linux:

| File or folder | Holds |
|---|---|
| `packs\` | the [Library](library.md)'s packs (`*.nerka-pack`) |
| `presets\` | [presets](library.md#presets) (`*.nerka-preset`) |
| `plots\` | kept [plots](signals.md#plots) |
| `signals` | saved signals and lifecycles, one spec per line |
| `checks` | saved [checks](checks.md), one spec per line |
| `patterns` | the [pattern configuration](cli.md#the-pattern-configuration): settings and rules |
| `profiles` | [profiles](formats.md#profiles) for text files, one per line |
| `protocols\` | protocol definitions loaded in Settings |
| `records` | per file: how it was last split into records, a profile forced on it, its offset |
| `prefs` | preferences (modes, times, ports, protocol rules, FIBEX at start, …) |
| `agent-signals` | per file: the signals an [agent](agents.md) defined on it |
| `history`, `search-history` | the Filter and Search boxes' histories |

The command line reads these files too ([What you saved](cli.md#what-you-saved)),
so `nerka` on this computer reads files, and finds signals and checks, as
the viewer does; `--no-saved` leaves them out.

Bookmarks are kept next to the log, as `<log>.nerka-marks`. Compressed MF4
data is unpacked into `%LOCALAPPDATA%\nerka\cache` (Linux:
`~/.cache/nerka`).

To move your setup to another machine, copy those files, or export a
[settings bundle](bundles.md):

```
nerka export -o mine.nerka-bundle
nerka import --dry-run mine.nerka-bundle
```

## Several windows

Each window is a program of its own, sharing one configuration. Saving
checks, signals or preferences in one window keeps what another window
saved meanwhile. When another window changed packs, presets, plots, checks
or signals, a bar says what, with **Reload** and **Not now**: nothing is
read by itself, so what you're looking at isn't changed under you.
