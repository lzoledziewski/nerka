---
title: "nerka: a fast log viewer for DLT, pcap and text logs"
description: "nerka opens big log files fast: filter and search in milliseconds, plot the values your logs carry, follow each ECU's boots, run checks for known problems, keep your queries in a library, group messages into patterns, and let an AI agent of your choice work with you. Text, JSON, AUTOSAR DLT and pcap, pcapng or MF4 captures. Windows, Linux and macOS."
---

# nerka

**A fast log viewer for big files.** Open a multi-gigabyte trace in a
second, filter it in milliseconds, plot the values your logs carry, follow
each device's boots, let checks point at known problems and keep the
queries you use in a library. Plain-text and JSON logs, automotive DLT,
and what travels inside pcap / pcapng captures and MF4 bus recordings.
Everything runs on your machine; bring your own AI agent if you like.

**[Download nerka](https://github.com/lzoledziewski/nerka/releases/latest)**
(Windows, Linux, macOS on Apple Silicon; no installer) ·
[source and issues](https://github.com/lzoledziewski/nerka) ·
[start here](user/getting-started.md)

![nerka on a demo drive: warnings and the timeouts query, picked from the Library for two ECUs, each colouring its lines; the timeouts query open in the Selection with its NFD (a level, a regex whose named group becomes the @timeout_ms signal, the $ecu parameter) and the Filter box holding what the picks expand to; speed and temperature plotted with bookmarks and a throttling threshold; a regex search for throttling in the bottom pane](user/img/nerka.png)

## Fast, on files of any size

Files are opened in place and indexed once; then every filter and search
runs over the whole file in tens of milliseconds: `apid == NAV AND level >=
WARN` over 1 GiB of DLT in 28 ms, the same inside a pcap capture in 28 ms,
`ERROR` over 1 GiB of text in 32 ms. A view of 100 million lines scrolls like
one of a hundred.

## From a bug report to its cause

1. **Open what you were sent:** a DLT trace, a pcap, an MF4 recording and
   the app's text log, as one view merged by time
   ([Files and formats](user/formats.md)).
2. **See what's in it:** the time span, the lines per level, each ECU's
   [boots](user/lifecycles.md) and how each ended, and what your
   [checks](user/checks.md) found in each: in the window, or
   [`nerka summary`](user/cli.md#summary).
3. **Narrow it down:** the Filter keeps the lines that matter, Search
   finds among them ([Queries](user/queries.md)); queries from your
   [Library](user/library.md) do it in one click, each in its colour.
4. **Plot the values** around it next to the boots, and measure with time
   cursors ([Signals and plots](user/signals.md)).
5. **Ask what's different:** [Patterns](user/patterns.md) turns a million
   lines into a page of messages; Compare lists what is new, gone or more
   frequent in the crashed boot than in the good ones.
6. **Keep and share it:** bookmarks with notes, a
   [preset](user/library.md#presets) of the whole analysis for the next
   trace, a [settings bundle](user/bundles.md) for your team, an
   [anonymized](user/cli.md#anonymize) copy of the trace for a bug report.
   Close the window: it comes back from 🕘 [Recent](user/gui.md#recent-sessions)
   as you left it.

An [AI agent](user/agents.md) can take the same steps with the command
line, or with you on your window.

## Plots that keep up with your logs

![the plot in its own window: speed, temperature with a threshold, gear and update state as coloured bands, battery voltage; three boots marked, two time cursors with Δt, bookmarks with notes](user/img/plot.png)

Name a value with a regex, pick it from the Library, or take it from a
FIBEX file, and it is plotted over time: numbers as lines, states as
coloured bands, boots as spans. Click a point to jump to its line; place
time cursors and read the Δt; mark limits; keep the plot for the next
trace. [Signals and plots →](user/signals.md)

## A library of the queries you know

![the Library with queries grouped by label, picks with their line colours, a query picked for two ECUs, and a search](user/img/library.png)

Write a query once ("warnings", "timeouts to this ECU", "the update's
state"), keep it in the Library and pick it on every trace: each pick
colours its lines, a parameter picks one query for several ECUs, named
groups become signals, a preset saves the whole analysis. The Library is
plain-text files you can share in git. [The Library →](user/library.md)

## Boots, and checks for known problems

![ECU1's three boots in the Signals panel with their outcomes and the issues found in each; the Checks pane with five checks, each overall and per boot](user/img/lifecycles-checks.png)

A lifecycle splits a trace into the boots of a device or the runs of an
app, and says how each ended: planned, crash, lost. Checks describe the
problems you already know in one line each (bursts, gaps, an event
without its answer, a value out of range) and find them overall and per
boot, in the window or with `nerka check`.
[Lifecycles →](user/lifecycles.md) · [Checks →](user/checks.md)

## What a log says, in patterns

**🧩 Patterns** groups a log's messages into templates, the parts that
vary as slots (`gear={D|P|N}`, `session <*> to <*>`), the rarest first:
a million lines read as a page of messages. **⚖ Compare** puts two sets
side by side (two boots, a good run and a bad one, two files) and lists
the patterns and values new, gone or more frequent, or what stayed the
same. Experimental, and tunable on the trace at hand.
[Patterns →](user/gui.md#patterns)

![the Patterns window on a demo drive: 9,844 lines as 16 patterns, each with its share, its count, its context (ECU, application, context) and its template, slots as <*> and states with their values ({D|P|N}); the rare ones last: a panic, a service not responding, a shutdown](user/img/patterns.png)

## Your AI agent, on your logs

nerka ships no model: bring Claude Code, Codex, Gemini CLI or another.
On its own, an agent analyses any file with the command line (JSON in
pages, a guide written for it); with you, **🤖 AI** opens it in a
terminal working on your window through MCP: it reads what you have open,
filters, plots and leaves its findings as 🤖 annotations you accept or
undo. [AI agents →](user/agents.md)

## User guide

1. [Getting started](user/getting-started.md): install, the demo trace, the first filter.
2. [The desktop viewer](user/gui.md): tabs, the Filter and Search boxes, bookmarks, patterns, windows, recent sessions, keys.
3. [The Library](user/library.md): queries you use again, presets.
4. [Signals and plots](user/signals.md): values taken from lines, plotted over time.
5. [Queries (NFD)](user/queries.md): the filter language, and how the boxes read what you type.
6. [Files and formats](user/formats.md): text, records, profiles, JSON, DLT, captures, several files as one view, times.
7. [Lifecycles](user/lifecycles.md): boots and runs of a device, and how each ended.
8. [Checks](user/checks.md): known problems found per log or per boot.
9. [The command line](user/cli.md): every command and option, `summary`, `anonymize`, JSON for scripts.
10. [AI agents](user/agents.md): an agent of your choice, with the command line or on your window (MCP), its findings as annotations.
11. [How patterns work](user/patterns.md): how lines become patterns and what Compare's score means.
12. [Protocol definitions](user/protocol-definitions.md): your own protocols in captures, in `.ksy` files.
13. [Settings bundles](user/bundles.md): export and import your setup.
14. [Settings and where things are kept](user/settings.md).

nerka is at 0.x: file formats, the query language and the window can still
change. Licensed under MIT or Apache-2.0.
