# Signal values (built)

A signal's value today is its regex group's capture (or a message's
argument). An **advanced value** replaces the capture with a value worked
out on the line: a constant, a computation, another signal's state. It
doesn't add a kind of signal or a second way to define one: a signal is
still one definition, one query, its options in one place (owner: advanced
gives a custom value, it doesn't create signals).

## Definition

A part `value(EXPR)`, next to `per(…)` and `default(…)`:

```
active:value($s == started)=/engine (?<s>started|stopped)/
kmh:value($v * 3.6)=/speed=(?<v>\d+)/
starts:default(0):value(@starts + 1)=/engine started/
req_at_reset:enum:value(@req)=/ECU reset/
gap:value(@t_rx - @t_tx)=
```

- With a query: a line carries a value when the query matches; `EXPR` is
  worked out there. Without `value`, nothing changes (the group's
  capture).
- The query is as today: it can't use signals (owner: so that filtering
  is deterministic). Only `EXPR` reads signals.
- **`EXPR`**: numbers, text (`'…'`, or a bare word compared with:
  `$s == started`), `$g` (a group of the line's regexes), `@x` (another
  signal's state on the line, as a filter reads it: an event on this line
  counts, so `value(@speed * 3.6)` on the speed's own line works; its own
  `@name`: its state before the line), `@x.elapsed`, `@x.remaining`, `+ -
  * /`, comparisons and `and / or / not` (1 or 0), parentheses, `has($g)`
  (1 if the group matched), `if(C, A, B)` (only the side chosen worked
  out). A value that needs something missing (a group
  that didn't match, a signal with no state yet and no default) is none:
  the line carries no value.
- **Kind:** given (`:num`, `:enum`, `:time`), else `num` if `EXPR` gives
  a number, `enum` if text.
- `per`, `default`, `all` / `filtered` and `off` as for any signal; a
  pack query's `signals:` options take `value(…)` too.

## A value per library query (owner)

A library query's named groups become signals, and picked queries that
capture one name feed one signal. A value belongs to its query, not to
the signal (owner: the same signal set from different queries): each
picked query's `signals:` entry may carry its own `value(…)`, edited in
the Library's query editor (**Signals**), not in the Signals panel. A
query that sets a signal with a value doesn't need the group
(`signals: active:value(1)` on `/engine started/`); such an entry isn't
stale. Kind, scope, lifecycle and default stay the signal's (the first
query's that gives one, ⚠ on a conflict), and **Save to pack** writes
them into every query that feeds the signal, each keeping its value. A
line several queries match takes the first picked one's value; the
signal's row counts those lines (⚠). The signal's row lists its queries
with their values; one opens in the Library's editor (an edited or local
query: its Selection editor). A query's value has its own groups (`$g`).
Internally a signal with values has a branch per query
(`ValueSig::branches`); one the user defines has one.

## Order and determinism

A signal's inputs are built before it (each one's series, cached as
usual); a signal reads its own state before each line. Signals reading
each other in a circle are an error naming it (`a → b → a`): simpler to
follow than values interleaved line by line, and a counter still works.
Reading a `filtered` signal is an error too (its events depend on the
filter). Lifecycles don't use signals with a value (a lifecycle's
`reset @x` or time signal), so no circle runs through one.

Parallelism: the query is searched as a regex signal's is (fast path, in
parallel), and each matched line's reads (groups, inputs' states) are
done in parallel. Only a value that reads its own state is worked out in
row order, over those reads (arithmetic only); the others in parallel.
The events are built per source and lifecycles and cached
(`SignalDef::value_series`, as a lifecycle's events), since a counter's
values depend on where lifecycles start.

## Recomputed from its inputs: not queryable

Without a query (`gap:value(@t_rx - @t_tx)=`), a signal is worked out
again on every event of a signal `EXPR` reads, from their states there.
Such a signal is **not queryable** (owner): the Signals panel, the plot,
the line window, `--json` and other values use it; a filter can't
(`'gap' is worked out from other signals: a filter can't use it`), as
with `filtered` signals. A signal whose value reads one is not queryable
either.

## GUI and CLI

- Signals panel → the signal form: **Advanced** turns the Group field
  into **Value**; the query may then be left empty (not queryable,
  said under the field). Preview shows the values.
- `--signal 'kmh:value($v * 3.6)=/speed=(?<v>\d+)/'`; the saved signals
  file stores the same line; a pack query's `signals:` options take
  `value(…)` too.
- The spec parser finds the `=` before the query outside parentheses
  (`value($s == started)`), and `:` likewise.

## Not in this design

- **Labels for enum values** (owner: a separate feature, on the text
  layer: an enum's values shown as names, as a protocol definition's
  `map:` does).
- Time-based processing (a rate, a moving average, debouncing, the value
  some time ago): checks are closer to it.
- A start and a stop line of different shapes need one query for both
  (`/(?<on>engine started)/ OR apid == PWR AND /shutdown/`, value
  `has($on)`), as signals do today.

## Tests

- Parser: `value(…)` read and written back, errors with positions, `=`
  and `:` inside parentheses.
- Values: constants, groups, arithmetic, comparisons, `has`, own state
  (a counter, reset by `per`), another regex signal's and another
  advanced signal's state, none where a group is missing.
- Not queryable: a filter on one is an error; a signal reading one is
  not queryable either; the panel and `--json` show it.
- Engine invariant: filters on advanced signals with a query, fast path
  against the per-line path.
