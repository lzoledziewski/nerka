---
name: nerka-review
description: Run nerka's review, either as a gate (before a merge or release) or as the periodic deep review from every perspective (architecture, code, human and AI usability, performance, security, CI, tests, docs), following docs/dev/review/. Use when asked to review the repository, run the review gate, or repeat the last review.
---

# nerka review

The procedure is in `docs/dev/review/README.md`; the items are in
`docs/dev/review/checklist.md`. Read both first. Then read the latest
`docs/dev/review/*-findings.md`, which holds the previous metrics and the open findings.

## Gate (asked to "run the gate", or before a merge or tag)

1. `bash tools/review-gate.sh --full`. Add `--bench` with
   `BENCH_BASE=<latest docs/dev/review/baseline/*.tsv>` if the change touches
   `core/src/engine`, `core/src/input`, `core/src/dsl` or `core/src/event.rs`.
2. Read the diff against the `gate` items it touches (ARCH-1, CODE-3, CODE-4, SEC-*).
3. Report PASS or FAIL with the failing IDs. WARN lines are listed, not blocking.

## Cycle (asked for a review, a deep review, or "repeat the review")

1. Never review in the owner's working copy, since a feature may be under way
   there. Make a worktree from the commit to review:
   `git worktree add -b claude/review-YYYY-MM-DD ../nerka-review <commit>`,
   and work only in it.
2. Free disk: the 1 GiB benchmark needs ~3 GB; put the files in the scratchpad or `BENCH_DIR`, not in the repo.
3. `bash tools/review-gate.sh --full --bench` (with `BENCH_BASE`). Run the
   benchmark when the machine is otherwise idle, not next to a fuzz run or a build.
4. Each perspective of `checklist.md`, by hand for the items without 🤖,
   either yourself or with the reviewer agents (below; when the owner asks
   for them, or for a cycle over every perspective).
   Look for bugs with tests: a suspected wrong result becomes a test that
   compares the fast path with the naive one (`run_on`) before it is called
   a finding. Try the CLI's error paths yourself.
5. Re-check every open finding of the last review.
   Then the GUI walk-through (`docs/dev/review/gui-walkthrough.md`): you
   drive the real window with computer use, which subagents can't. Leave
   it out only if the owner says so, and say so under "Not covered".
6. Generate missing inputs (synthetic only; see "Inputs" in the last findings).
7. Write `docs/dev/review/YYYY-MM-DD-findings.md` in the same format as the last one, with the metrics side by side.
8. Fix S1 findings with a regression test. Leave everything else as findings.
   Don't change the owner's GUI decisions (`docs/dev/gui-decisions.md`) or open issues unasked.
9. Commit on the review branch. Ask before pushing (the owner's rule).

## GUI walk-through on its own (asked for a GUI or usability walk-through)

Follow `docs/dev/review/gui-walkthrough.md` in the owner's checkout (it
only reads; the window runs with a configuration in your scratchpad), and
report its table in the conversation unless the owner asks for a file.

## With reviewer agents (step 4 and 5 of the cycle)

The reviewers are `.claude/agents/review-*.md`, one per perspective; their
shared rules and report format are in `docs/dev/review/reviewers.md`. You
are the lead and the only one who writes in the worktree.

1. Run step 3 first and wait for it: the reviewers use its build, its logs
   and its benchmark, and must not run next to the benchmark.
2. Start the reviewers the owner asked for (all nine by default) in one
   message, in parallel. Each prompt names: the worktree's absolute path,
   the commit, the last reviewed commit, `target/review` in the worktree,
   a scratch folder of its own (`<scratchpad>/review/<agent>/`), the last
   findings file, the baseline compared against, and the owner's focus.
   `review-blackbox` gets less: the absolute path of `target/debug/nerka`,
   the worktree (only to run the generator), its scratch folder, and the
   tasks (its default ones unless the owner gave others). Don't tell it
   what the trace holds. For its task 6, seed a config folder in your
   scratchpad (`<dir>/nerka/checks` and `signals`: two checks for the demo
   drive, one off, a lifecycle for ECU1's boots) and name the folder and
   the variable to set; don't say what is in it. For tasks 1–5 give it an
   empty config folder, and tell it to set `APPDATA` / `LOCALAPPDATA`
   (Windows paths) or `XDG_CONFIG_HOME` before its first command:
   `help agent` lists the saved queries and signals it finds, and the
   owner's own must never reach it (review 2026-11-29).
3. While they work, don't build or run heavy jobs in the worktree.
4. When all have reported:
   - Add each test from "Tests for the lead", run it, and keep the
     finding only if the test fails as the reviewer said (or mark it
     read, not shown). One finding at a time, one test each.
   - Run the measurements they asked for, on the idle machine.
   - Merge: one finding per problem (two reviewers on one problem become
     one finding citing both items), ranked by severity, numbered `R<n>`.
     Check the severities against README.md; a reviewer's S1 that isn't
     shown is S2 at most until it is.
   - Grade `review-blackbox`'s answers against what the trace holds (for
     the demo drive: `core/examples/gen_demo.rs`'s header and code, and
     `examples/packs/demo.nerka-pack`; for task 6, the checks you seeded:
     did it find and run them, the one that is off included?). A wrong answer is a finding (AIX,
     S2 when it was given as sure): find the step of its session that
     misled it. Its "Where I got stuck" rows are findings when nerka's
     help or output was at fault, not the agent.
   - Move "For other perspectives" lines to the reviewer they name only if
     nobody covered them; otherwise drop them.
5. Then go on with step 6 of the cycle. Say in the findings' "Method"
   which reviewers ran and which model each used.

## Rules that apply here

- CLAUDE.md's rules hold: fast vs naive tests, grammar comment for DSL changes, before / after numbers for performance changes.
- Findings are concrete: input → wrong output, with `file:line` and a test or command that shows it. "Plausible" ones say so.
- Don't mark something fixed that wasn't verified by a test or a run.
