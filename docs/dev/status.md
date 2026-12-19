# Status & next steps

Snapshot of where the project stands, kept short so that it reads in one
go. When the state changes, update it here and add the change to
`history.md` (under the next release).

_Last update: 2026-12-19 (the review before 0.5.0, `review/2026-12-19-findings.md`)._

**Where the rest is:**
- `docs/user/` (home `docs/index.md`): the user guide, shipped and on GitHub Pages; this folder (`docs/dev/`) is the ledger. What goes where: CLAUDE.md → "Documentation".
- `docs/dev/gui-decisions.md`: the owner's GUI decisions ("GUI as of now"), deliberate choices to keep. **Read it before changing the UI.**
- `docs/dev/features.md`: each built feature as it stands, with the owner's decisions about it (DLT and captures, signals, FIBEX, protocol definitions, search manager).
- `docs/dev/history.md`: what each release changed, newest first.
- Design: `sources-and-signals.md`, `search-manager.md`, `lifecycles.md`, `checks.md`, `protocol-definitions.md`, `bundles.md`, `text-profiles.md` (first slice built), `patterns.md` (built), `ai.md` (built), `stack-dumps.md` (not built), `records.md` (built), `workspaces.md` (recent sessions built, named ones not), `ai-evaluation.md`, `tcp-and-diagnostics.md` (built); reviews: `docs/dev/review/`.

## Decisions pending with the owner

Don't settle these silently: ask.

1. **Level detection** (`text-profiles.md`, its open questions): only upper-case tokens (`ERROR`, `[WARN]`, `level=INFO`) in the first 160 bytes are recognised; JSON without a level key falls back to that scan. A profile's level rule isn't built; protocol level maps are a choice.
2. **Bookmark storage:** currently a sidecar `<log>.nerka-marks` next to the log. The alternative is a central app-data folder when the log's directory is read-only.
3. **DLT column widths:** resizable per tab but not saved. Save them (globally or per file)?
4. **Releases on macOS:** an Apple Silicon archive (unsigned, plain binaries, not holding a release back if it fails; owner). Open: signing and notarising (an Apple Developer account), an `.app` bundle, Intel Macs.
5. **Copying multi-line messages:** a decoded message's own line breaks and tabs show as spaces in the views and are kept only in the line window (Enter). Ctrl+C / Copy in the views copy the display text; the line window's Copy message / Copy line keep the formatting. Neither single rule is good: the original formatting breaks the one-row-per-line, tab-separated paste (spreadsheets, grep), the display text loses stack traces and JSON. To revisit (a copy mode, or a second shortcut).
6. **Pulling a needed query into the Selection** (needs a discussion first) and **query signals with saved signals' options** (a feature of its own, later).
7. **Patterns: presence on Compare rows** (`A 3/3 · B 0/5`): to confirm (`patterns.md`).
8. **Stack dumps** (`stack-dumps.md`): a split or a profile, which formats, the saved records format, a wait-for view; not now.
9. **Labels for enum values** on the text layer (an enum's values shown as names): a feature of its own, not designed.
10. **Signals in a view sorted by time** (review 2026-12-19 R12): a state carries across files and a counter doesn't restart, while signals.md says per file. Per file there too, or one timeline (and the guide says so)?

## State

- Builds and runs on **Windows** (MSVC, debug and release); Linux builds and tests run in CI and ship in the releases, and a local VM (Ubuntu 24.04, GNOME on Wayland, software rendering) runs the tests and the GUI; macOS: CI only.
- Work goes through branches; `main` is pushed to GitHub when the owner says so (never push unasked). Open GitHub issues are the owner's to-do list.
- **CI and releases:** `.github/workflows/ci.yml` runs fmt, clippy and the tests on Linux and Windows for pushes to `main` or a `release/*` branch and every PR, and on macOS non-voting (owner: no Mac to check it on); after the tests each starts `nerka-gui --screenshot` on a generated DLT with three plotted FIBEX signals and keeps the PNG (the only check of a real window on Linux and macOS). CI also runs `cargo deny check` (`deny.toml`: permissive licences only, egui's fonts excepted, their texts in `licenses/fonts/` and in the release archives; the advisories it ignores all come through eframe) and, on pull requests, a DCO sign-off check (the maintainer's commits are exempt). `release.yml` builds `nerka` + `nerka-gui` for Linux (Ubuntu 22.04, glibc 2.35+, `.tar.gz`), Windows (`.zip`) and macOS on Apple Silicon on a `v*` tag and publishes them; tags with a `-` (`v0.4.1-alpha.1`) are pre-releases and never become GitHub's Latest; run by hand it only builds artifacts. The crates are `publish = false`.
- **Version:** `0.5.0-alpha.3`, a pre-release; `0.4.0` is the last release. **Releases (owner):** a release has its branch, `release/X.Y.Z`, cut from `main`; its work is merged there, its pre-releases are tagged on it (`vX.Y.Z-alpha.N`), and once they end it is merged into `main`, where `vX.Y.Z` is tagged.

## Next steps

The open work, in no fixed order; the open review findings are in `docs/dev/review/2026-12-19-findings.md` (before 0.5.0: the S2s R8–R11; for the owner: R12), `2026-11-29-findings.md` (among them: a session opening any path it names, R11) and `2026-11-28-findings.md`.

- **0.5.0:** TCP and diagnostics in captures, built (`tcp-and-diagnostics.md`). Not built: CAN / ISO-TP (needs a design; TECMP / ASAM CMP with it), pairing for native SOME/IP. Built: **capture rules** (`capture-rules.md`): `udp=` / `tcp=` / `eth=` rules, UDP replies matched by their source port, Ethernet frames by EtherType. Built: **advanced signal values** (`signal-values.md`): `value(EXPR)` in place of a capture. To reconsider for a later alpha (owner): **time bookmarks**, a bookmark at a moment with no line of its own (a plot cursor kept).
- **Performance at scale** (`review/2026-11-14-performance-findings.md`, "Still open"): lanes built on the UI thread at first, the merge by time on one thread, the MF4 reader, lanes with defaults drawn point by point, P5, P6, a parallel `.dlt` index.
- **Benchmark:** the baselines are `review/baseline/bench-*.tsv` (`tools/bench.sh`); the mixed-view cases aren't in `tools/bench.sh` yet.
- **Time per file and profiles** (`text-profiles.md`): the level rule, anchors and a zone per file not built. **Saved views** (`workspaces.md`): named sessions and the CLI's not built.
- **`ui/src/main.rs`'s size:** `App` and its frame are left, 3,775 non-test lines; the panels that hold a tab while using the app's fields are still in `App::frame` (taking them out needs the borrows rearranged).
- **Later, with the MCP server:** files opened in parallel with one progress total (R18); follow / tail mode (a file truncated while mapped can fault, 11-07 R13); DLT `raw ~` without rendering every message (11-07 R14).

## Known limitations

- The line index uses 8 bytes per line (≈94 MB per 12 M lines); a block-compressed index is planned.
- No follow/tail mode: if a file is truncated while it is mapped, reads may fault on Linux; Windows refuses to shorten a mapped file, so there the writer's truncation fails instead.
- Only UTF-8/ASCII text is handled; invalid bytes are shown as U+FFFD.
- The GUI binary is ~19 MB on Linux. The size on Windows hasn't been measured.
- DLT: only files with storage headers, version 1 only; FIBEX only in the common convention (non-verbose messages; no value tables, no FIBEX 4.x specifics yet); arrays/structs/fixed-point arguments shown as hex; time in UTC only; the message index is built single-threaded (~280 ms per GiB).

## Where state lives

Nothing is stored in the cloud.

- **Nerka:** how text files are split into records (`records`), search histories, prefs, query packs (`packs\`), presets (`presets\`) and kept plots (`plots\`) in `%APPDATA%\nerka\` (Linux: `~/.config/nerka/`); bookmarks as `<log>.nerka-marks` next to the log. Copy those files to move them to another machine.
- **Agent sessions** (Claude Code) are local to the machine they ran on. The project's decisions and state belong in this repo (`CLAUDE.md`, this file, `sources-and-signals.md`, `architecture-analysis.md`), so a new session on any machine starts from the repo.

## Licensing (owner)

- **`MIT OR Apache-2.0`** for the core and the apps. Goal: the core stays OSS; extensions (plugins / DLLs, planned WASM or C ABI) can be sold as closed source. A permissive licence allows that; it also allows others to sell closed forks, which the owner accepts for now. Code already published under it stays available under it.
- **No CLA**; contributions need a **DCO** sign-off (`Signed-off-by:` in every commit, `git commit -s`), checked in CI, and come in under the project's licence (inbound = outbound). This rules out relicensing the core later without every contributor's consent, which the owner accepts. Contributor docs: `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `.github` templates.
- The plugin interface is also the licensing boundary: keep it stable and documented.
- **Licence files:** `LICENSE-MIT` (copyright line "Copyright (c) 2026 Łukasz Żołędziewski", as in the About dialog) and `LICENSE-APACHE` (the canonical Apache 2.0 text from apache.org) are in the repo root and ship in the release archives.
