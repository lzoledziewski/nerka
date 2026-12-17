---
title: "Protocol definitions"
description: "Describe your own protocol in a Kaitai Struct (.ksy) file so nerka decodes it from UDP datagrams and TCP streams in pcap, pcapng and MF4 captures."
---

# Protocol definitions

A protocol nerka doesn't know can be described in a `.ksy` file: a
[Kaitai Struct](https://kaitai.io) structure with a `-nerka:` section that
names the fields, columns, level and which datagrams in captures are the
protocol's. Load one with `nerka --protocol FILE` (and `--protocol-port
NAME=PORT` or `--route`), or in the GUI: ⚙ Settings → Protocols. Two
examples ship in `examples/protocols/`: `dlt.ksy` (DLT, checked against
nerka's own DLT reader) and `sensor.ksy` (a small sensor datagram).

## The language: a Kaitai Struct subset

What is read; anything else is an error naming the key, at its line and column:

- `meta`: `id`, `endian` (`be`, `le`, or `switch-on` + `cases`), `bit-endian: be`; `title`, `doc`, `ks-version`, `license`, `application`, `file-extension`, `xref`, `encoding`, `tags` are accepted and ignored.
- `seq` attributes: `id`, `type`, `size`, `size-eos`, `if`, `repeat` (`expr` + `repeat-expr`, `eos`, `until` + `repeat-until`), `enum`, `contents`, `valid` (a value, or `eq` / `min` / `max` / `any-of` / `expr`), `terminator`, `encoding`, `consume: true`, `doc`.
  - Types: `u1`…`u8`, `s1`…`s8`, `f4` / `f8` (with `be` / `le` suffixes), `b1`…`b64` (bit fields, most significant bit first; `b1` is a boolean), `str` / `strz`, a user type (sized or not), a `switch-on` type (`cases`, `_` for the default), or none (bytes). A sized `str` / bytes with a `terminator` is cut at it (NUL-padded ids).
- `enums`: per type, `value: label` (or `value: { id: label }`); found like types (the type's own, then its parents').
- `instances`: `value` (with an optional `enum`: the number as that enum's value, so `{x:name}` and `kind: name` show its label), or `pos` with `type` / `size` (read from the node's stream); `if`.
- `types`: nested, each with `meta` (`endian`, also switched at runtime), `seq`, `instances`, `types`, `enums`; a type name is looked up in the type's own types, then its parents'.
- Expressions: integers (decimal, `0x`, `0b`, `0o`, `_` separators), floats, `true` / `false`, strings, `enum::label`; `_root`, `_parent`, `_io.size`, `_` (in `valid` and `repeat-until`); `a.b`, `a[i]` (bytes and lists), `.length` / `.size`, `.to_i`; `not`, `and`, `or`, `?:`, comparisons, `|` `^` `&` `<<` `>>` `+` `-` `*` `/` `%`, unary `-` `~`. Precedence as in Kaitai (Python's: comparisons bind more loosely than bit operations, so `htyp & 4 != 0` is `(htyp & 4) != 0`). Integers wrap; `/` rounds down and `%` is never negative (Kaitai's rule); dividing by zero has no value. A boolean (a `b1`, a comparison, `and` / `or` / `not`) meets only booleans: `flag == 1`, `flag != 0`, `flag & 1`, `flag + 1`, a `b1`'s `valid: 1`, case `1:` of a `switch-on` on a boolean and `map` key `1:` of a boolean are errors when the definition loads; write `flag`, `not flag`, `flag == true`, `true:` / `false:`. `&` `|` `^` of two booleans is a boolean. `and`, `or` and `not` take numbers too (`0` is false). A `b1` with an `enum` is its number. A user type used as a value is its object (its text, or its bytes as hex). Inside a list, an element's fields are reached through the list (`args[0].value`).
- Not yet: `params`, `process`, `imports`, `io`, `pad-right` / `include`, `eos-error`, `_io.pos` / `_io.eof`, methods (`to_s`, …), little-endian bit fields, recursive types, switch-on types on instances, lists of instances.

A field that isn't there (its `if` is false) has no value. `==` and the
orderings with it are false and `!=` is true, as in NFD, where a missing
field only satisfies `!=` and `!~`; arithmetic with it has no value.

## Text: templates and partial decoding

`-nerka-text` on a type says how its objects read as text:

```text
template := piece*
piece    := TEXT | '{' EXPR (':' FORMAT)? '}' | '[' template ('|' template)* ']'
FORMAT   := dec | sdec | hex | str | name | sep=TEXT
```

<!-- {% raw %} -->
`{expr}` is an expression in the type's context, shown as its value reads:
numbers in decimal, a `str` as text, bytes as hex (`1f 02`), an enum by its
label, an object by its own template (else its bytes as hex), a list joined by
spaces. Formats: `dec` / `sdec` (bytes as one unsigned / signed number in the
type's byte order: 128-bit values), `hex` (numbers as `0x1f`), `str` (a `str`
decoded as UTF-8, bytes as they are; one trailing NUL dropped), `name` (an enum
label, or nothing), `sep=` (a list's separator). `[a|b]` shows the first
alternative whose values are all there and not empty, or nothing; `[[`, `]]`,
`{{`, `}}`, `||` are the characters, and in a run of `]` inside a group the
group closes first.
<!-- {% endraw %} -->

`-nerka-partial: TEMPLATE` on an attribute: it never makes its message
invalid. A list keeps the elements read before one that can't be, and shows
the template for the bytes after them (`_rest`) when any are left; any other
attribute that can't be read shows the template with its bytes. DLT's
payload: `<undecoded> {_rest:hex}` after the arguments read, as native DLT.

## The `-nerka:` section

```yaml
-nerka:
  name: DLTK                     # the `proto` field and column; not a native protocol's name
  framing: { length: len }       # each message says its size (read from TCP too); or `datagram` (one per UDP payload)
  match: [ 3491, { port: 3490, src: 10.0.0.0/8 } ]   # default rules (optional)
  fields:                        # what NFD sees, in this order
    ecu:  { from: body.ecu, else: origin.channel }
    apid: body.ext.apid
    type: { from: body.ext.mstp, map: { 0: log, 1: app_trace } }
    mode: "body.verbose ? 'verbose' : 'non-verbose'"
    payload: { from: body.payload, costly: true }   # its template's text
  level:
    if: has_ext and body.ext.mstp == 0
    from: body.ext.mtin
    map: { 1: fatal, 2: error, 3: warn, 4: info, 5: debug, 6: trace }
  uptime: body.tmsp / 10000.0    # seconds
  pair:                          # requests and their answers (optional; see below)
    request: { if: kind == 1, key: id }
    answer: { if: kind == 2, key: id, last: not pending, outcome: { from: result } }
  columns:                       # after `time`; the last one is the payload (name its field `payload`)
    - { name: tmsp, from: body.tmsp / 10000.0, decimals: 4, width: 11 }
    - { name: ecu, width: 4 }
    - payload
```

A value is an expression, or a map: `from` (an expression), `if`, `map` (from
the value to a name), `else` (a value used when there is none: `if` false, a
missing field, no entry in `map`), `decimals` (numbers), `render` (`hex` or
`text`). A field also takes `kind` (`str`, `u64`, `f64`, `name`; else inferred:
numbers and booleans `u64`, floats `f64`, the rest text) and `costly`. Field
names are lower case and not NFD's own (`raw`, `level`, `bookmark`, `proto`,
`file`, `nfd`, and `net.` names, which are the capture's own). `level` maps to level names (checked when the file loads).
`origin.channel`, `origin.secs` and `origin.usecs` are what the container
knows about the message. A column names a field (with an optional `width`), or
defines its own value with `name` and `from`. Call the last column's field
`payload`, as the native protocols do: in a capture of several protocols that
column is headed `payload`, and `payload ~ …` then finds every protocol's
lines. Field values are as read; cells
show control characters as spaces, and the detailed view keeps line breaks and
tabs (as native DLT shows payloads).

### Requests and their answers: `pair:`

A protocol of requests and answers (diagnostics: UDS over DoIP) says which
messages are which, and what a request and its answers share:
`request: { if, key }` and `answer: { if, key, last, outcome }`, each an
expression (`outcome` a value, with `map`). Lines are paired in their
order: an answer goes to the open request with the same key; it is the
request's last unless `last` is false (a "pending" answer, more to come);
a request whose key is still open replaces the earlier one, which stays
unanswered. A source of such a protocol has four more fields:

| field | on | value |
|-------|----|-------|
| `rt` | an answer | milliseconds since its request |
| `pending` | the last answer | how many answers came before it |
| `answered` | a request | its last answer's `outcome` (`answered` without one), or `none` |
| `pair` | both | the other's line in its file, from 1 (`--json` lines have it as `"pair"`) |

They are worked out the first time a query asks for one (one pass over
the file). The line window links a request to its answer and back. A
definition can't name its own fields `rt`, `pending`, `answered` or
`pair`.

## Example: DoIP and UDS

`examples/protocols/doip.ksy` reads DoIP (ISO 13400, TCP and UDP port
13400) and the UDS service inside its diagnostic messages: the service by
name (`service`, and `resp`: `request`, `positive`, `negative`), the
negative response code (`nrc`), the session, data identifiers (`did`,
named for the common `F1xx` ones, shown with their number: `vin 0xf190`;
add your own to its `did` enum), routine ids, P2 / P2* from a session's
answer, the UDS message's bytes as hex (`uds`, for any byte pattern:
`uds ~ /^2e f1 90/`) and the message as text (`payload`, as every protocol's). Levels: a negative answer (not
"pending", 0x78) and a DoIP NACK are errors, positive answers info,
requests and pending answers debug. It pairs a request with its answers,
by the tester's and the ECU's addresses and the service.
`examples/packs/uds.nerka-pack` has queries for it (negative answers,
pending ones, refused security access, unanswered requests, slow answers,
the session as a signal); `cargo run -p nerka-core --example gen_doip --
doip.pcap` writes a session to try them on.

```
nerka --protocol examples/protocols/doip.ksy filter 'answered == none OR rt > 1000' doip.pcap
nerka --protocol examples/protocols/doip.ksy --pack examples/packs/ search --pick uds.negative doip.pcap
```

## Matching: which datagrams are whose

A **rule** names what it cares about; the rest matches anything. As text
(CLI, settings): `3490`, `30000-30100`, `udp=3490`, `tcp=13400`,
`eth=0x88F7`, or
`port=3490,src=10.0.0.0/8,dst=fe80::1,sport=50000,vlan=5,transport=tcp`; `*`
matches every datagram. Keys: `port` (destination), `udp` / `tcp` (a port
or range on that transport only), `sport`, `src`, `dst` (IPv4 / IPv6
address or network), `vlan` (any of the datagram's tags), `transport`
(`udp` or `tcp`; none: both, so `3490` reads UDP and TCP). On TCP a rule
matches a connection: `port` is the server's port (where the connection
was opened to, from its SYN; without one in the capture, the lower port),
`sport` the client's, `src` and `dst` each direction's own, and both
directions are read. On UDP a datagram is matched by its destination
port; when no rule matches it, by its source port (as if sent the other
way), so a reply from a known port is read: a DoIP vehicle
identification answer from port 13400 to the tester's. Only a protocol
whose messages say their length (`framing: { length: … }`, DLT,
SOME/IP) reads TCP. A datagram goes to the protocol of the **most
specific** matching rule (more conditions, then longer address prefixes; a
port range counts as one condition, as a single port does, and so does a
transport named). Of equally specific rules, a user's rule wins over a
default one (`--route DLTK:3490` takes port 3490 from native DLT's
default), then the protocol listed first (DLT, SOME/IP, syslog, then
loaded definitions).

**Ethernet frames that aren't IP** are matched by their EtherType:
`eth=0x88F7` (after any VLAN tags), with `vlan`, and `src` / `dst` as MAC
addresses (`eth=0x88B5,src=02:00:00:00:00:01`); IP rules never match them,
nor they IP, and IPv4, IPv6 and the VLAN tag types aren't EtherTypes a
rule can name. A definition reads one message per frame (`framing:
datagram`; the padding Ethernet adds to short frames is ignored) or splits
a frame into messages (`framing: { length: … }`); in its `match:`,
`{ eth: 0x88B5 }`. They come from pcap and pcapng (Ethernet and Linux
cooked captures) and MF4 `ETH_Frame` records. Frames no rule matches are
counted by EtherType in the capture's notes.

**802.3 frames** have a length where the EtherType would be (below
0x0600), then an LLC header: DSAP, SSAP, control. `eth=llc` matches them,
`eth=llc,sap=0x42` those of one DSAP; the definition reads the frame
from its LLC header on, up to its length (the padding after it isn't
read). A SNAP header with OUI 000000 carries an EtherType, and the frame
is read as one of that type (`eth=0x88B5`, or IP). An 802.3 frame's
`net.ethertype` is the value in the frame (its length: `net.ethertype <
0x600`), and `net.sap` its DSAP. The capture's notes count the ones no
rule reads by DSAP (`llc sap 0x42: 3`).

**A rule fits its protocol.** Every protocol reads UDP; DLT, SOME/IP and
a definition whose messages say their length (`framing: { length: … }`)
read TCP too; only definitions read Ethernet frames that aren't IP. A rule
naming what its protocol can't read is an error (`--route syslog:tcp=514`:
syslog reads UDP only; `eth=` for DLT; `tcp=` in the `match:` of a
`framing: datagram` definition); Settings shows what each protocol reads
and offers only that as a rule's layer. A rule without a transport
matches whichever its protocol reads. Such a rule saved before is left out
when a capture opens, with a note saying why.

A protocol's rules are the user's (`--route NAME:RULE`, Settings) if any, else
its defaults: a native protocol's port list (`--dlt-port`, …), a definition's
`match:`. A protocol can be turned off (`--disable-protocol NAME`, Settings),
for every capture or for one capture of a tab (its Files window). The
transport (`input/capture/net.rs`) hands the router the addresses, ports and
VLAN tags of each datagram, reassembled ones included; MF4 `DLT_Frame`
channels still go straight to native DLT.

The same facts are fields of every message in a capture, in the words of the rules: `net.src`, `net.dst` (addresses as
text; MAC addresses on an Ethernet frame, none where the capture doesn't
give them), `net.sport`, `net.port` (destination; on TCP, this direction's;
none on an Ethernet frame), `net.vlan` (the outer tag; no value when
untagged), `net.transport` (`UDP`, `TCP`, `ETH`, `LLC`), `net.stream` (a TCP
connection's number), `net.ethertype` (an Ethernet frame's; on 802.3 the
length), `net.sap` (an 802.3 frame's DSAP). They aren't columns and aren't in `raw`; the line
window lists them. Each sender (addresses, ports, VLAN) is kept once, and a
message stores its number in the bits of its index entry, so they cost no
memory per message (an offset in a file is now at most 1 TiB). At most
65,536 senders are kept: a capture of spoofed or garbled addresses can't
grow the table further, and its later senders' messages have no `net.*`
values (`CaptureStats::senders_not_kept`). The table's hash is std's
randomly seeded one, so a crafted capture can't make its lookups collide.

## Limits on untrusted definitions

Definitions will come from other people (packs, bundles), so loading and
reading never panic: file size, YAML nesting, expression and template length
and depth, types, nodes, list lengths and evaluation depth are bounded
(instances using each other in a circle have no value); a read outside the
message has no value; arithmetic wraps. Tests feed damaged definitions and
random messages to the reader.
