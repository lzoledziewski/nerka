# Reviewer agents

The cycle review (`README.md`) can run as one agent or as a lead with a
reviewer per perspective. The reviewers are `.claude/agents/review-*.md`;
this file holds the rules they share. The lead follows
`.claude/skills/nerka-review/SKILL.md`, which starts them.

| Agent | Checklist items |
|---|---|
| `review-architecture` | ARCH |
| `review-correctness` | CODE, TEST |
| `review-performance` | PERF |
| `review-security` | SEC, SUP |
| `review-human` | HUX |
| `review-agent-ux` | AIX, with the source |
| `review-blackbox` | AIX-4 … AIX-6, HUX-1 as an agent using nerka: the binary and its help, no source, no docs |
| `review-docs` | DOC |
| `review-parity` | ARCH-11, AIX-9: what the GUI saves and does, reachable from the command line and by an agent |

`review-blackbox` differs from the others: it never reads the repository,
gets the binary's path and tasks instead of a worktree to review, and
reports its answers and where it got stuck (its own format, in its file).
The lead grades its answers against what the trace holds.

GATE and every 🤖 item are the lead's: `tools/review-gate.sh` runs them
before the reviewers start. A reviewer reads its items' results in the
gate's output and goes on from there.

## What a reviewer is given

The lead's prompt names:
- the **worktree** to review (an absolute path) and the **commit**;
- the **gate's output** folder (`target/review` in the worktree: `*.log`,
  `bench.tsv`, `bench-compare.tsv`);
- a **scratch folder** of the reviewer's own, for inputs, scripts and output;
- the **last findings** file (`docs/dev/review/YYYY-MM-DD-findings.md`);
- the **focus** the owner asked for, if any.

## Rules

1. **Read only.** Never edit, create or delete a file in the worktree,
   commit, switch branches or push. Inputs, scripts and screenshots go in the
   scratch folder. The reviewers share one worktree, and the lead is the
   only writer there.
2. **Synthetic inputs only**: the generators in `core/examples/gen_*`, the
   demo drive (`gen_demo`), small scripts of your own. Never real logs or
   captures, never files outside the worktree and the scratch folder.
3. **Use what is built.** The gate built the workspace: run
   `target/debug/nerka` (`.exe` on Windows) and `target/debug/nerka-gui`
   rather than `cargo run`. Cargo is fine for an example or a test; it waits
   for the build lock while another reviewer holds it.
4. **No timing.** Other reviewers share the machine, so times taken now mean
   nothing. Performance comes from the lead's benchmark (`bench.tsv`,
   `bench-compare.tsv`). Memory and counts (`nerka open` → `index mem`,
   match counts) are fine to take. A measurement you need goes into your
   report for the lead to run on an idle machine.
5. **Show it, or say it is read.** A finding is **shown** when a run proves
   it: the command, the input (how it was generated) and the wrong output.
   It is **read** when it comes from reading the code; say so, with
   `file:line`. A suspected wrong result in the engine is a test that
   compares the fast path with the naive one (`run_on`, CLAUDE.md): write
   that test into your report (where it goes and its code) for the lead to
   add and run. Don't call a read finding shown.
6. **Stay in your items.** Something outside them goes under "For other
   perspectives" in one line, not as a finding.
7. **Re-check the last review's open findings** whose first item is one of
   yours (the findings tables, "Open findings of earlier reviews, re-checked"
   and "Open findings carried forward"): fixed, still open (with today's
   evidence) or no longer relevant. A finding the owner decided (`decided`,
   `won't fix`, `postponed`) is not reopened; note it only if what was
   decided no longer holds.
8. **Don't repeat what was checked.** "Not findings" in the last findings
   lists what was looked at and found fine; look again only if the code
   changed.
9. The owner's decisions hold: `docs/dev/gui-decisions.md`,
   `docs/dev/features.md` and the "Decisions pending" of `docs/dev/status.md`
   are not findings. A change that goes against one is (ARCH-9, HUX-3).

## Report

The reviewer's final message is its report; the lead merges the reports
into the findings file. Use these sections, in this order, in Markdown:

```
## <agent> — <commit>

### Findings
| Item | Sev | Finding | Evidence | Shown / read | Recommendation |
(most severe first; S1–S4 as in README.md; IDs are the lead's to give)

### Tests for the lead
(per finding that needs one: the file and module, the test's code, what it
should print before the fix)

### Last review's open findings
| ID | Then | Now | Evidence |

### Metrics
(the numbers your perspective adds to the metrics table: name, value, how)

### Checked, not findings
(one line each, so the next review doesn't repeat them)

### Not covered
(what you didn't get to, and why)

### For other perspectives
(one line each, naming the agent)
```

Keep each finding concrete: input → wrong output, or the rule and the line
that breaks it. No finding is better than a vague one.
