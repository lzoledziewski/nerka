# TCP, DoIP / UDS and more of SOME/IP in captures

Status: **built**: TCP streams, DoIP / UDS as a definition with requests
paired with their answers, SOME/IP service discovery and SOME/IP-TP.
Not built: CAN / ISO-TP (needs a design of its own), pairing for native
SOME/IP.

## What an analyst asks

- "The tester sent `22 F1 90`: did the ECU answer, how fast, and with
  which NRC?" (UDS over DoIP, TCP 13400)
- "Why did the client never get the event?": was the service offered,
  was the eventgroup subscribed, was the subscription acknowledged?
  (SOME/IP service discovery)
- "The method's answer is 40 kB": SOME/IP over TCP, or SOME/IP-TP
  segments over UDP.
- "This capture holds the DLT the viewer read from the daemon":
  `dlt-daemon` serves DLT on TCP 3490.

Before this design, captures read UDP only: TCP frames were dropped
without a note, SOME/IP's payload was hex (service discovery included),
and diagnostics (on TCP 13400) never reached a definition.

## Decisions (owner)

- **A protocol is the same on either transport**: a
  rule names ports, addresses and VLAN tags, and matches UDP and TCP
  alike; `3490` (`--dlt-port 3490`, a saved `route=DLT:3490`) reads DLT
  on UDP and on TCP port 3490. The transport shows in NFD
  (`net.transport == TCP`) and may be named in a protocol's rules when
  one is wanted (`port=13400,transport=tcp`). Saved rules keep their text
  and widen to TCP: no format change, no migration step.
- **A message over several segments** gets the time of the segment that
  completes it, as a datagram gets its last fragment's.
- **DoIP / UDS as a protocol definition**, not a native reader: DoIP is
  an auxiliary stream; a `.ksy` shipped with nerka
  (`examples/protocols/doip.ksy`), added like any definition.
- **SOME/IP SD**: one row per SD message, its entries in the payload
  text.
- **Levels**: UDS gets them (negative response ERROR, `0x78` pending
  DEBUG, DoIP NACK / generic NACK ERROR, positive responses INFO,
  requests DEBUG); SOME/IP stays without (what is an error there isn't
  settled).
- **DID / routine / DTC names**: a table in the definition (its `enums`),
  not ODX (overkill).
- **DoIP over TLS**: not read; its segments count among those no protocol
  reads.
- **Requests paired with responses** (section 6), for definitions that
  say how (`doip.ksy` does).
- **A named DID or routine shows its number too** (`vin 0xf190`), so a
  search of the row text for its hex still finds it; the UDS bytes are
  also a hex field (`uds`) for any byte pattern.

## The layers

```
frame ─▶ net (IP, fragments) ─┬─ UDP datagram ─────────────▶ router ─▶ Protocol::split
                              └─ TCP segment ─▶ streams ───▶ router ─▶ Protocol::frame_len
```

### 1. TCP streams (`input/capture/stream.rs`)

- A **half-stream** is one direction of a connection: addresses, ports,
  VLAN tags. Two half-streams that mirror each other are one
  **connection**, numbered in order of appearance (`net.stream`, as
  Wireshark's `tcp.stream`); a SYN after FIN / RST on the same ports
  starts a new one.
- Segments are put in order by sequence number (wrapping, `u32`):
  retransmitted bytes are dropped, overlaps trimmed, early segments held
  until the bytes before them arrive.
- **Bounded memory**, as for IP fragments: held bytes per half-stream and
  in all, half-streams kept at most, and a capture-time timeout. When a
  bound is hit, or at FIN / RST / the end of the capture, the missing
  bytes become a **gap**: a skip row of a new kind (`SkipKind::StreamGap`,
  with the frame and how many bytes are missing), the partial message
  before it dropped, reading resumes at the next message start.
- **Starting mid-stream** (the capture began after the SYN, or after a
  gap): the protocol finds the next message start (`Protocol::sync`,
  below).
- Checksums aren't checked (captures on the sending host carry offloaded,
  wrong ones).
- **Zero copy where it can**: a message that lies whole in one segment's
  payload is indexed in the mapped file, as a UDP message is; one spread
  over segments is copied to the side buffer, as a reassembled datagram
  is (`Framed`'s side-buffer bit).
- The same code serves MF4 `ETH_Frame` records (they go through `Net`).
- No dependency (own reader, as for IP).

### 2. Messages in a byte stream (`Protocol`)

Two methods, used only on streams:

```rust
/// The length of the message starting at `head[0]`.
fn frame_len(&self, head: &[u8]) -> FrameLen;   // Need(n) | Len(n) | NotMessage
/// Where the next message starts in `buf`, after a gap or mid-stream.
fn sync(&self, buf: &[u8]) -> Option<usize>;    // default: the first offset whose
                                                // frame_len is Len and is followed
                                                // by another (or by the buffer's end)
```

- **DLT**: `message_len` exists (`input/dlt/mod.rs`); a serial header
  (`DLS\x01`), when the daemon sends one, is a strong sync point;
  without it sync rests on plausible headers (the weakest case).
- **SOME/IP**: the protocol version byte and the length; TCP magic
  cookies (`0xFFFF0000` / `0xFFFF8000`) mark starts.
- **Definitions** (`.ksy`): `framing: { length: … }` gives `frame_len`
  (the bytes needed are where the expression's last field ends); an
  optional `-nerka: sync:` expression would give a strong marker (DoIP:
  `inverse == version ^ 0xff`; not built, the default serves
  `doip.ksy`). `framing: datagram` can't read a stream:
  its rules match UDP only.
- **syslog** over TCP (octet counting, RFC 6587, or one per line): later.

### 3. Rules and fields

- A rule matches both transports unless it names one (`tcp=13400`,
  `capture-rules.md`; or `transport=tcp` /
  `udp`; CLI `--route`, Settings → Captures → Rules ▸ gets a column).
  The port options (`--dlt-port`, `--someip-port`, `--protocol-port`)
  keep their names and match both.
- New `net.*` fields: `net.transport` (`UDP`, `TCP`), `net.stream` (the
  connection number; none for UDP).
- `open --json` and the notes report frames not read and why (TCP to no
  protocol, other IP protocols) and stream gaps.

### 4. DoIP and UDS (`examples/protocols/doip.ksy`)

- **DoIP** (ISO 13400-2): header `version, ~version, type u16, length
  u32`, `framing: { length: 8 + len }`, default rule port 13400; types
  named (vehicle identification, announcement, routing activation
  request / response, alive check, entity status, power mode, diagnostic
  message and its acknowledgements, generic NACK); fields `type`, `sa`,
  `ta`, `vin`, `eid`, `code` (routing activation and NACK codes, named).
- **UDS** inside a diagnostic message (a `switch-on` on the SID): fields
  `sid`, `service` (named), `resp` (`request`, `positive`, `negative`),
  `nrc` (named), `sub` (sub-function without bit 7), `spr` (the
  suppress-positive-response bit), `did` (0x22 / 0x2E / 0x2F; several in
  one 0x22 request: the first as the field, all in the text), `rid`
  (0x31), `uds` (the UDS bytes as hex, built only when a query uses it).
  Payload text by templates:
  `ReadDataByIdentifier+ vin 0xf190 "TSTVIN00000000042"`.
- **Names and data of DIDs, routines, DTCs**: enums in the definition
  (`did: { 0xF190: vin, … }`), and a DID's data decoded by a `switch-on`
  on it (a VIN as text, a counter as a number), both supported by the
  language now. Users extend their copy; Kaitai's `imports` (not in the
  subset yet) would later let a vehicle's table live in a file of its own
  next to the shipped definition.
- What the language gained for it: reading over a stream (section 2),
  pairing (section 6, `-nerka: pair:`) and `enum` on value instances; the
  rest (enums, `switch-on` types, instances, levels, templates) was
  there.
- UDS over CAN (ISO-TP, MF4 `CAN_DataFrame`) later, a design of its own;
  whether the UDS part of the definition can then be reused under ISO-TP
  is part of it.

### 5. SOME/IP, the rest (native)

- **Service discovery**: entries (Find, Offer / StopOffer, Subscribe /
  StopSubscribe, SubscribeAck / Nack: by type and TTL 0) with service,
  instance, major version, TTL, eventgroup, and their options (IPv4 / IPv6
  endpoints with transport and port, multicast), listed in the row's
  payload text and the field `sd` (one row per SD message; queries take
  entries by regex). The header's reboot flag (`sd.reboot`) marks the
  sender's restart, a natural reset for a lifecycle.
- **SOME/IP-TP**: segments (type bit 0x20, offset in 16-byte units, more
  flag) assembled by the capture (`capture/segments.rs`,
  `Protocol::segment` / `join`) per sender and (service, method, client,
  session, interface version, message type), as Wireshark keys them;
  bounded as fragments are (1,024 waiting, 30 s, 16 MiB a message); the
  message shown once, with its own type; one that lost a segment is a
  note and a skip.
- **Payloads** from FIBEX / ARXML: designed in `sources-and-signals.md`,
  not part of this design.

### 6. Requests and their responses (pairing)

A UDS request and its response are two messages, two rows. Without
pairing nothing says they belong together: "requests nobody answered" or "answers
slower than 50 ms" can't be filtered, only approximated by a check per
service (`missing /62 F1 90/ within 50ms`), which can't tell two
overlapping requests apart.

Pairing lets each response find its request:

```
line  time          sa→ta      UDS                     added by pairing
101   10:00:00.000  0E80→1001  22 F190                 answered=positive rt=63
102   10:00:00.020  1001→0E80  7F 22 78 (pending)      pending of 101
103   10:00:00.063  1001→0E80  62 F190 "TSTVIN…"       rt=63 pending=1 (request: 101)
```

- **Key**: the definition says what pairs and which is the final answer
  (`-nerka: pair:` with a key, request, response and final expression:
  for UDS the tester's and ECU's addresses, swapped on the answer, and
  the service; `7F … 78` not final). Not the connection: a definition
  sees no `net.` fields. Native SOME/IP could pair the same way by
  (service, method, client, session); not built.
- **Fields** added: `rt` (ms from the request to the final answer, on
  the response), `pending` (how many `0x78` between), `answered` (on the
  request: `positive`, `negative`, `none`), `pair` (the other's line in
  its file). Queries then say what is
  wanted: `answered == none`, `rt > 50`,
  `service == ReadDataByIdentifier AND resp == negative`. P2 / P2* come
  in the session control response (`50 xx`, P2 in ms, P2* in 10 ms), so a
  signal can carry the ECU's own and a check compare `rt` with it.
- **Jump**: the line window shows the paired line and goes to it (and
  `--json` lines carry `"pair"`), as for a bookmark.
- **A pack** (`examples/packs/uds.nerka-pack`): negative responses,
  pending storms, security access denied, unanswered requests, slow
  answers (`slow(ms)`: a number, since NFD can't compare `rt` with a
  P2 signal), the session as an enum signal.
- **Cost**: one pass over the paired protocol's messages (a hash map of
  open requests, bounded), run the first time a query asks for a pair
  field, so opening isn't slower; a paired line costs a hash map entry
  (~80 B; diagnostic traffic is small).
- **Generated session** for the tests and the guide:
  `core/examples/gen_doip.rs`, checked by `core/tests/doip_ksy.rs`.

## Not built

- **CAN / ISO-TP** (MF4 `CAN_DataFrame`): a design of its own; whether
  the UDS part of `doip.ksy` can be reused under ISO-TP is part of it.
- **Pairing for native SOME/IP** (section 6).
- **`-nerka: sync:`** for definitions (section 2), **syslog over TCP**,
  **DoIP over TLS** (its segments count among those no protocol reads).

## Performance

1 GiB `big.dlt` (12.5 M messages), release, Windows: the UDP pcap's index
and searches are unchanged by TCP (198 / 203 ms); the same DLT as a TCP
stream (`dlt_to_pcap --tcp`, 598 k segments of 1460 bytes) indexes in
~305 ms (1.5x UDP), `apid == NAV AND level >= WARN` 29 ms on both, the
same counts. Each message is read once: `split` reads the whole messages
of a segment and `frame_len` only the one left at its end (reading each
twice, `frame_len` then `split`, took 420 ms).
