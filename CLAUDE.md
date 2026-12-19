# Working on Nerka (guide for AI agents and contributors)

Read `docs/dev/nerka_architecture_implementation_spec_v_0.md` (requirements) and
`docs/dev/architecture-analysis.md` (decisions, deviations, roadmap) first.

## Layout
- `core/` — `nerka-core`, the UI-free engine. **All** filtering, parsing and
  format logic lives here.
- `cli/` — `nerka` binary. Thin; prints results from core.
- `ui/` — `nerka-gui` (egui). Displays results and sends query strings; must not filter or parse logs itself (spec §4).

## Commands
```
cargo test --workspace                       # all tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo deny check                             # dependency licences / advisories (deny.toml)
cargo run -p nerka-cli -- filter 'level >= ERROR AND raw ~ /SSL/' app.log
cargo run -p nerka-gui -- app.log --query 'level >= ERROR'
cargo run -p nerka-cli -- --signal 'v=/v=(?<v>\d+)/' filter '@v > 100' app.log   # signals (@name)
cargo run -p nerka-cli -- filter --json -m 50 --fields apid 'level >= ERROR' trace.dlt   # JSON Lines in pages (--skip N; -c first); exit 0 found, 1 none, 2 error
cargo run -p nerka-cli -- open --json trace.dlt          # what a file is: fields, time span, levels (core/src/agent.rs)
cargo run -p nerka-cli -- help nfd                       # the grammar (core/src/dsl/grammar.txt) and examples
cargo run -p nerka-cli -- help agent                     # the agents' guide (cli/src/agent_guide.md; `help skill`: as a SKILL.md; every command in it is run by a test)
cargo run -p nerka-cli -- marks --add 42 --note 'the first error' app.log   # an agent's bookmark (author `ai`, merged into an open window)
cargo run -p nerka-cli -- mcp                            # MCP server (stdio) on the nerka window focused last (NERKA_WINDOW=pid: that one); cli/src/mcp.rs -> core/src/link.rs -> ui/src/instance.rs -> ui/src/agent.rs
cargo run -p nerka-cli -- filter --before 30s --after 2s 'payload ~ /watchdog/' trace.dlt   # lines around a match by time (NFD: before(30s, …), after, around)
cargo run -p nerka-cli -- --fibex ecu1.xml filter 'apid == NAV' trace.dlt        # DLT non-verbose via FIBEX
cargo run -p nerka-cli -- --someip-port 30501 filter 'proto == SOMEIP AND type == ERROR' trace.pcap   # protocols by UDP port
cargo run -p nerka-cli -- --protocol examples/protocols/dlt.ksy --protocol-port DLTK=3491 filter 'proto == DLTK AND apid == NAV' trace.pcap   # a protocol definition (.ksy, docs/dev/protocol-definitions.md)
cargo run -p nerka-core --example gen_doip -- doip.pcap   # a DoIP / UDS session (core/tests/doip_ksy.rs checks examples/protocols/doip.ksy on it)
cargo run -p nerka-cli -- --protocol examples/protocols/doip.ksy filter 'answered == none OR rt > 1000' doip.pcap   # requests paired with answers (-nerka: pair:)
cargo run -p nerka-cli -- --records 'start=/\d{4}-\d\d-\d\d/' filter 'level >= ERROR' app.log   # multi-line records
cargo run -p nerka-cli -- --merge filter 'apid == NAV' ecu1.dlt ecu2.dlt bus.pcap   # several files as one view (by time with --merge)
cargo run -p nerka-cli -- --lifecycle 'ecu1: lines ecu == ECU1; reset uptime; planned payload ~ /shutdown/' lifecycles trace.dlt   # ECU1's boots
cargo run -p nerka-cli -- --pack examples/packs/ --lifecycle 'ecu1: lines ecu == ECU1; reset uptime; planned {sys.shutdown}' --signal 'ota(s):enum:per(ecu1):default(idle)=ecu == ECU1 AND /OTA (?<s>\w+)/' filter '@ota == idle' trace.dlt
cargo run -p nerka-cli -- --check 'storm: lines level >= ERROR; rate 25 per 1s' check -e 2 trace.dlt   # checks: issues and facts
cargo run -p nerka-cli -- --check 'lost: lines /timeout/; missing /connected/ within 200ms' --check 'bursts: lines @lost.event; rate 2 per 60s' check trace.dlt   # a check feeds a check (@name)
cargo run -p nerka-cli -- patterns --rare --in 'level >= WARN' --queries trace.dlt   # message patterns (experimental, core/src/pattern.rs); --lines N lists each one's lines
cargo run -p nerka-cli -- patterns --rule 'apid == NAV: keep Elapsed' --set new-slots=2 --stats trace.dlt   # tuned without a rebuild: <config>/nerka/patterns, --pattern-config FILE (core/src/pattern/config.rs)
cargo run --release -p nerka-core --example loghub_bench -- DIR   # patterns scored (GA, FGA) on LogHub-2.0's labelled 2k samples (*_structured_corrected.csv in DIR; not in the repo); --config FILE, --set, --rule
cargo run -p nerka-cli -- anonymize -o shared.dlt --keep Elapsed trace.dlt   # every word made up, patterns kept (core/src/anonymize.rs)
cargo run -p nerka-cli -- compare --in 'apid == NAV' good.dlt bad.dlt   # patterns and slot values new, gone, changed between two sets (--a/--b: two filters of one file)
cargo run -p nerka-cli -- --pack examples/packs/ expand -l ota -p cam=CAM1 --parts   # pack picks -> NFD
cargo run -p nerka-cli -- --pack examples/packs/ search --in 'level >= WARN' -l ota -p cam=CAM1 app.log
cargo run -p nerka-cli -- export -o mine.nerka-bundle --only packs   # settings bundle (docs/dev/bundles.md)
cargo run -p nerka-cli -- import --dry-run mine.nerka-bundle         # its plan; --conflicts both|theirs|mine
cargo run --release -p nerka-core --example gen_log -- big.log 1024   # 1 GiB test log
cargo run --release -p nerka-cli -- search -c --stats ERROR big.log  # benchmark
cargo run --release -p nerka-core --example gen_dlt -- big.dlt 1024   # 1 GiB DLT test file
cargo run --release -p nerka-cli -- filter -c --stats 'apid == NAV AND level >= WARN' big.dlt
cargo run --release -p nerka-core --example dlt_to_pcap -- big.dlt big.pcap   # the same DLT as a pcap (VLAN, UDP, fragments)
cargo run --release -p nerka-core --example dlt_to_pcap -- big.dlt big2.pcap --ports 3490,3491 --copy   # every datagram on both ports
cargo run --release -p nerka-cli -- filter -c --stats 'apid == NAV AND level >= WARN' big.pcap
cargo run --release -p nerka-core --example dlt_to_mf4 -- big.dlt big_z.mf4 --deflate   # the same DLT as an MF4 (DZ blocks; --one-block, or no --deflate)
cargo run --release -p nerka-core --example gen_fibex_dlt -- nv.dlt nv.xml 3072 40   # non-verbose DLT + its FIBEX (40 messages)
cargo run --release -p nerka-core --example perf_signals -- nv.pcap nv.xml 30   # open, filters, 30 FIBEX signals, plot build and frame, timed
cargo run --release -p nerka-cli -- --unpack-dir cache filter -c --stats 'apid == NAV AND level >= WARN' big_z.mf4  # 1st run unpacks, then cached
cargo run --release -p nerka-core --example probe_capture -- trace.pcapng log.mf4   # structure of real captures, no payload
powershell -ExecutionPolicy Bypass -File tools/screenshot.ps1 -Out shot.png -AppArgs app.log  # GUI screenshot (Windows)
cargo run -p nerka-gui -- nv.dlt --fibex nv.xml --plot m0_speed --screenshot shot.png   # the app saves its own window, then closes (any OS; CI)
cargo run -p nerka-core --example gen_demo -- demo.dlt   # the demo drive (+ examples/packs/demo.nerka-pack); in release archives
bash tools/docs-shots.sh                              # the user guide's screenshots of it (docs/user/img/plot.png, library.png)
bash tools/review-gate.sh --full                      # review gate: build gates, fuzz, metrics (docs/dev/review/)
bash tools/bench.sh target/bench 1024 5 > bench.tsv   # the benchmark above as TSV; `tools/bench.sh compare a.tsv b.tsv`
KSY=1 bash tools/bench.sh target/bench 1024 5 > bench.tsv   # + the DLT definition against native DLT (NERKA_BIN: binaries elsewhere)
# bench.sh also measures 30 FIBEX signals, the plot, peak heap and GUI frames (SIGNALS=0 / GUI=0 leave them out)
```

Reviews (a gate before a merge or release, a deep review each cycle): `docs/dev/review/README.md`,
checklist `docs/dev/review/checklist.md`, latest findings `docs/dev/review/*-findings.md`.

CI (`.github/workflows/ci.yml`) runs fmt, clippy and tests on Linux and Windows (and macOS, non-voting), a GUI screenshot on each (`--screenshot`, kept as artifacts), `cargo deny`, and a DCO sign-off check on pull requests (`CONTRIBUTING.md`; commit with `git commit -s`); `release.yml`
builds Linux/Windows/macOS (Apple Silicon, non-voting) archives and publishes a release on a `v*` tag (a pre-release with a `-`).

`docs/dev/status.md` records the current state, the decisions pending with the owner
and the next steps; read it first, and update it (with a line under the next release in
`docs/dev/history.md`) when the state changes. `docs/dev/gui-decisions.md` holds the owner's
GUI decisions: read it before changing the UI, and record new ones there.
`docs/dev/features.md` describes each built feature and the owner's decisions about it;
`docs/dev/history.md` is what each release changed (read on demand).

## Documentation: the guide and the ledger
- `docs/user/` (home `docs/index.md`) is the **user guide**: how nerka works
  now, no dates, owner tags or review IDs. It ships in the release archives
  and on GitHub Pages (`docs/_config.yml` leaves `docs/dev/` out; Liquid runs
  on these pages, so wrap a literal `{{` or `{%` in `<!-- {% raw %} -->` …
  `<!-- {% endraw %} -->`). A user-visible change updates its page in the
  same change.
- `docs/dev/` is the **ledger** for working on nerka: status, history,
  decisions, designs, reviews. **What gets an entry**:
  a decision of the owner's that constrains later work (in the feature's
  design doc, or `gui-decisions.md`), a state change (a release, a feature
  built, an open question added or closed: `status.md` plus a line under
  the next release in `history.md`) and review findings. Fixes, refactors, tests, docs and small
  tweaks get none: the commit message is the record. A request that says
  `no-ledger` gets no entry; `record this` gets one.
- Keep the ledger current, not cumulative: when a decision is settled or
  replaced, delete what no longer applies (git keeps it) instead of
  striking it through or keeping the alternatives.

## Rules
- Line numbers are 0-based `LineNo` (u64) internally; add 1 only for display.
- Never lose or modify the original line (`raw`); normalized fields are lazy.
- New input formats implement `input::LogSource`; the engine must not care about formats.
  A new protocol inside captures implements `input::proto::Protocol` and gets
  a UDP port list in `CaptureOptions`; DLT is one of them.
- Protocol definitions (`input/proto/ksy`): `core/tests/ksy_dlt.rs` checks the
  DLT definition (`examples/protocols/dlt.ksy`) against native DLT; keep it
  passing, and keep the language subset in `docs/user/protocol-definitions.md` current.
- Long operations take `&Progress` and check `is_cancelled()` per chunk.
- Search changes: every engine test runs the fast path against the naive
  per-line path (`run_filter` in `engine/search.rs`). Keep that invariant and
  add a test for every bug.
- DSL changes: update the grammar in `dsl/grammar.txt` (it is `dsl/mod.rs`'s
  doc and `nerka help nfd`) and add parser tests, including error positions.
- JSON is hand-written (`core/src/json.rs`, no serde; `docs/dev/ai.md`); `--json`
  objects are built in core (`core/src/agent.rs`) so the MCP bridge can answer with the same.
- Performance-sensitive changes: report before/after numbers from the `--stats` benchmark above.
- Keep dependencies few and justified in the PR description (spec §3.1).
- A breaking change to a saved file's format (packs, presets, plots, checks,
  signals) adds a migration step to `bundle::STEPS` and a test on a sample
  of the old format (`docs/dev/bundles.md`); never change a format silently.
