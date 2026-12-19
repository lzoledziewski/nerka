# Capture rules: transports named, UDP replies, Ethernet frames

Status: **built** (`input/capture/route.rs`, `net.rs`, `mod.rs`; GUI
`ui/src/protocols.rs`). It extends the rules of
`tcp-and-diagnostics.md` § 3 and the guide's "Matching" section
(`docs/user/protocol-definitions.md`).

## Decisions (owner)

- **A bare port matches both transports**, as before (`3490`,
  `--dlt-port 3490`, saved rules): no migration step. `udp=` / `tcp=`
  limit a rule to one.
- **UDP replies are matched by default**: a datagram whose destination
  port matches no rule is matched by its source port.
- **Keys `udp=`, `tcp=`, `eth=`**: the layer and its port or EtherType in
  one key; `transport=` still reads.
- **TECMP / ASAM CMP comes with CAN**, in the CAN / ISO-TP design, not
  before.
- **Rules fit their protocol**: what a protocol reads (`Reads`: UDP;
  TCP if `Protocol::streams`; Ethernet frames if `Protocol::frames`,
  definitions only) bounds its rules. A rule naming what it can't read is
  an error (`--route`, a definition's `match:`, the Settings row);
  Settings shows each protocol's and offers only those as a rule's layer
  (a choice, not text). A saved rule from before is left out when a
  capture opens, with a note.

## What is wrong now

- **A rule doesn't show its transport.** `3490` matches UDP and TCP
  (owner: a protocol is the same on either transport); naming one needs
  `transport=tcp`, a second key that reads as an afterthought.
- **`port` means two things.** On TCP it is the server's port, and both
  directions of the connection match. On UDP it is the destination only,
  so a reply sent *from* the known port is missed: a DoIP vehicle
  identification response goes from ECU port 13400 to the tester's
  ephemeral port, and the rule `13400` never sees it.
- **Frames that aren't IP are dropped.** `net.rs` reads Ethernet (VLAN
  tags included) only as far as IPv4 / IPv6; any other EtherType is
  counted as "other". gPTP (`0x88F7`), AVTP (`0x22F0`), TECMP / ASAM CMP
  (`0x99FE`) and a vendor's own EtherType can't reach a definition.

## Rules

A rule names a **layer** with its port or EtherType, then optional
conditions, as `key=value` pairs (the text form stays):

| Rule | Matches |
|---|---|
| `udp=3490` | UDP datagrams to (or, see below, from) port 3490 |
| `tcp=13400` | TCP connections to server port 13400, both directions |
| `3490`, `port=3490` | both transports, as today |
| `eth=0x88F7` | Ethernet frames of that EtherType (after VLAN tags) |
| `udp=30490,src=10.0.0.0/8,vlan=5` | with conditions, as today |
| `eth=0x88B5,src=02:00:00:00:00:01` | conditions on an Ethernet frame |

- `udp=` / `tcp=` take a port or a range, as `port=` does. `transport=`
  stays readable; a rule is written back in the shorter form
  (`port=13400,transport=tcp` → `tcp=13400`).
- `eth=` takes a hex or decimal EtherType. Its conditions are `vlan`,
  `src` and `dst` (MAC addresses); `port`, `sport`, `udp`, `tcp` beside
  it are errors. `eth=0x0800`, `0x86DD` and the VLAN tag types are
  errors that say IP is matched by port rules.
- Specificity counts a named layer as a condition, so `udp=3490` wins
  over `3490` for the same datagram.
- **UDP replies:** a datagram is matched on its destination port first;
  when no rule matches it, it is matched again as if sent the other way
  (its source port as the port). A rule on a destination therefore wins
  over one on a source, and the reply of a request/response protocol on
  a known port is read.
- **Saved rules:** text in settings, bundles and definitions; old text
  parses as before, so no migration step. Rules written by this version
  (`tcp=`, `eth=`) don't parse in older versions.

## Ethernet frames

- **Where they come from:** pcap / pcapng with Ethernet link type, Linux
  cooked captures (their protocol field is the EtherType) and MF4
  `ETH_Frame` records. Raw IP and loopback captures have no EtherType.
- **Messages:** a `framing: datagram` definition reads one message per
  frame, its bytes from after the EtherType and VLAN tags (padding to 60
  bytes included: the definition's lengths say where a message ends);
  a length-framed one splits a frame into messages as it splits a UDP
  payload. No reassembly across frames.
- **Fields** (in the words of the rules): `net.transport` `ETH`;
  `net.ethertype` (number); `net.src`, `net.dst` the MAC addresses as
  text (`02:00:00:00:00:01`); `net.vlan` as now; `net.sport`,
  `net.port`, `net.stream` have no value. A sender (MACs, VLAN,
  EtherType) is kept once, as an IP sender is.
- **802.3 frames** (a length below 0x0600 where the EtherType would be,
  then LLC; owner: a keyword, never a length): `eth=llc`, `sap=0x42` for
  one DSAP. The definition reads from the LLC header on, cut to the
  length. SNAP with OUI 000000 is read as the EtherType it carries (IP
  too). The frame keeps the value it has as its EtherType (owner: a
  supplement, not a replacement: filtering by EtherType stays easy):
  `net.ethertype` is the length, `net.sap` the DSAP besides,
  `net.transport` `LLC`. `Datagram::is_llc` is an EtherType below 0x0600;
  a rule's `eth=llc` is `route::LLC` (1, below any 802.3 frame read).
  Unread ones are counted by DSAP. GUI: Port `llc 0x42`.
- **Report:** frames no protocol reads are counted by EtherType in the
  capture's notes and `open --json` (the busiest three, then how many
  others), as UDP ports are.
- **Definitions:** `match: [ { eth: 0x88B5 } ]`;
  `match: [ { udp: 13400 }, { tcp: 13400 } ]`; `match: [ 13400 ]` stays
  both.
- **CLI and GUI:** `--route NAME:eth=0x88B5`. Settings → Protocols →
  rules: the Transport column becomes **Layer** (any, UDP, TCP,
  Ethernet), and Port takes the EtherType when the layer is Ethernet;
  the address columns take MAC addresses there.

## Not in this design

- **TECMP / ASAM CMP** decapsulation (owner: with CAN): its inner
  Ethernet frames would go back through the transport, its CAN / LIN /
  FlexRay frames need the CAN design.
- Link types other than Ethernet.

## Tests

- Rules: read and written back, every error, specificity of a named
  layer, the reply match (a datagram from 13400 to an ephemeral port).
- A generated pcap with frames of a made-up EtherType, tagged and
  untagged, read by a small definition; the same frames as MF4
  `ETH_Frame` records; the `net.*` fields and the report of unread
  EtherTypes.
- `ksy_dlt.rs` and the DoIP tests unchanged; DoIP gets a UDP vehicle
  identification request and its response in `gen_doip`.
