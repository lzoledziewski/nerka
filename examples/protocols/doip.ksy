# DoIP (ISO 13400-2) and the UDS (ISO 14229-1) its diagnostic messages
# carry, as a protocol definition: vehicle announcements on UDP 13400, and
# a tester's diagnostics on TCP 13400 (docs/user/protocol-definitions.md;
# the design: docs/dev/tcp-and-diagnostics.md).
#
#   nerka --protocol examples/protocols/doip.ksy filter 'proto == DOIP AND resp == negative' trace.pcap
#
# Fields: ptype (the DoIP payload type), sa / ta (source and target logical
# addresses), vin, code (a NACK's or a routing activation's); for UDS: sid,
# service (the request's service, on its responses too), resp (request,
# positive, negative), nrc, sub (a sub-function without its suppress bit),
# spr (that bit), session, did, rid, p2 / p2star (ms, from a session
# control response), uds (the UDS message's bytes as hex, for any byte
# pattern: uds ~ /^2e f1 90/), payload (the message as text, as the last
# column shows it). Level: a negative response is an error, a pending one
# (0x78) debug; DoIP NACKs and refused routing activations are errors;
# positive responses info; requests debug. Pairing adds rt (ms from the
# request to an answer), pending (pending answers before the last one),
# answered (on a request: positive, negative or none) and pair (the other's
# line).
#
# Names of your vehicle's DIDs and routines: add them to the `did` and
# `routine` enums of your copy, and DIDs whose data is text to `is_text`.
meta:
  id: doip_message
  title: DoIP message with the UDS it carries
  license: MIT OR Apache-2.0
  endian: be
seq:
  - { id: version, type: u1 }
  - id: inverse
    type: u1
    valid:
      expr: _ == (version ^ 0xff)
  - { id: ptype, type: u2, enum: doip_type }
  - id: len
    type: u4
    valid:
      max: 0x1000000
  - id: body
    type: body
    size: len
    -nerka-partial: "{_rest:hex}"
instances:
  # 2 error, 4 info, 5 debug
  severity:
    value: "ptype.to_i == 0x0000 or ptype.to_i == 0x8003 ? 2 : ptype.to_i == 0x0006 ? (body.rresp.code.to_i == 0x10 ? 4 : 2) : ptype.to_i != 0x8001 ? 4 : body.diag.uds.resp.to_i == 2 ? (body.diag.uds.nrc.to_i == 0x78 ? 5 : 2) : body.diag.uds.resp.to_i == 1 ? 4 : 5"
types:
  body:
    seq:
      - { id: nack, type: u1, enum: nack_code, if: _root.ptype.to_i == 0x0000 }
      - { id: eid, size: 6, if: _root.ptype.to_i == 0x0002 }
      - { id: vin_req, type: str, size: 17, encoding: ASCII, if: _root.ptype.to_i == 0x0003 }
      - { id: announce, type: announcement, if: _root.ptype.to_i == 0x0004 }
      - { id: rreq, type: routing_req, if: _root.ptype.to_i == 0x0005 }
      - { id: rresp, type: routing_resp, if: _root.ptype.to_i == 0x0006 }
      - { id: alive, type: u2, if: _root.ptype.to_i == 0x0008 }
      - { id: status, type: entity_status, if: _root.ptype.to_i == 0x4002 }
      - { id: power, type: u1, if: _root.ptype.to_i == 0x4004 }
      - { id: diag, type: diag, if: _root.ptype.to_i == 0x8001 }
      - { id: ack, type: diag_ack, if: _root.ptype.to_i == 0x8002 or _root.ptype.to_i == 0x8003 }
      - { id: rest, size-eos: true }
    instances:
      sa:
        value: "_root.ptype.to_i == 0x8001 ? diag.sa : _root.ptype.to_i == 0x0004 ? announce.sa : _root.ptype.to_i == 0x0005 ? rreq.sa : _root.ptype.to_i == 0x0006 ? rresp.sa : _root.ptype.to_i == 0x0008 ? alive : ack.sa"
        if: "_root.ptype.to_i == 0x8001 or _root.ptype.to_i == 0x8002 or _root.ptype.to_i == 0x8003 or _root.ptype.to_i == 0x0004 or _root.ptype.to_i == 0x0005 or _root.ptype.to_i == 0x0006 or _root.ptype.to_i == 0x0008"
      ta:
        value: "_root.ptype.to_i == 0x8001 ? diag.ta : _root.ptype.to_i == 0x0006 ? rresp.ta : ack.ta"
        if: "_root.ptype.to_i == 0x8001 or _root.ptype.to_i == 0x8002 or _root.ptype.to_i == 0x8003 or _root.ptype.to_i == 0x0006"
    -nerka-text: "[{nack:name} {nack:hex}][EID {eid}][VIN {vin_req}][{announce}][{rreq}][{rresp}][address {alive:hex}][{status}][power mode {power}][{diag}][{ack}][{rest}]"
  announcement:
    seq:
      - { id: vin, type: str, size: 17, encoding: ASCII }
      - { id: sa, type: u2 }
      - { id: eid, size: 6 }
      - { id: gid, size: 6 }
      - { id: action, type: u1 }
      - { id: sync, type: u1, if: _io.size > 32 }
    -nerka-text: "VIN {vin} address {sa:hex} EID {eid} GID {gid}"
  routing_req:
    seq:
      - { id: sa, type: u2 }
      - { id: activation, type: u1 }
      - { id: reserved, size: 4 }
      - { id: oem, size: 4, if: _io.size > 7 }
    -nerka-text: "activation {activation:hex}"
  routing_resp:
    seq:
      - { id: ta, type: u2 }     # the tester
      - { id: sa, type: u2 }     # the DoIP entity
      - { id: code, type: u1, enum: routing_code }
      - { id: reserved, size: 4 }
      - { id: oem, size: 4, if: _io.size > 9 }
    -nerka-text: "[{code:name} ]{code:hex}"
  entity_status:
    seq:
      - { id: node, type: u1 }
      - { id: max_sockets, type: u1 }
      - { id: open_sockets, type: u1 }
      - { id: max_size, type: u4, if: _io.size > 3 }
    -nerka-text: "sockets {open_sockets}/{max_sockets}[ max {max_size}]"
  diag:
    seq:
      - { id: sa, type: u2 }
      - { id: ta, type: u2 }
      - id: uds
        type: uds
        size-eos: true
        -nerka-partial: "{_rest:hex}"
    -nerka-text: "{uds}"
  diag_ack:
    seq:
      - { id: sa, type: u2 }
      - { id: ta, type: u2 }
      - { id: code, type: u1 }
      - { id: previous, size-eos: true }
    instances:
      nack: { value: code, enum: diag_nack_code, if: _root.ptype.to_i == 0x8003 }
    -nerka-text: "[{nack:name} {code:hex}|ack][ {previous}]"

  # --- UDS: the service byte, then what the service puts after it ----------
  uds:
    seq:
      - { id: sid, type: u1 }
      - { id: req_sid, type: u1, if: sid == 0x7f }
      - { id: nrc, type: u1, enum: nrc, if: sid == 0x7f }
      - { id: spr, type: b1, if: has_sub }
      - { id: sub, type: b7, if: has_sub }
      - { id: did, type: u2, enum: did, if: has_did }
      - { id: rid, type: u2, enum: routine, if: base.to_i == 0x31 and resp.to_i != 2 }
      - { id: p2, type: u2, if: sid == 0x50 and _io.size >= 6 }       # ms
      - { id: p2_10ms, type: u2, if: sid == 0x50 and _io.size >= 6 }  # 10 ms
      - { id: more_dids, type: u2, enum: did, repeat: eos, if: sid == 0x22 }
      - { id: text, type: str, size-eos: true, encoding: ASCII, if: is_text }
      - { id: data, size-eos: true, if: not is_text }
    instances:
      # 0 request, 1 positive, 2 negative
      resp: { value: "sid == 0x7f ? 2 : (sid & 0x40) != 0 ? 1 : 0", enum: resp_kind }
      # the request's service, on its responses too
      base: { value: "sid == 0x7f ? req_sid : (sid & 0x40) != 0 ? sid & 0xbf : sid", enum: service }
      mark: { value: "sid == 0x7f ? '-' : (sid & 0x40) != 0 ? '+' : ''" }
      has_sub:
        value: "sid != 0x7f and (base.to_i == 0x10 or base.to_i == 0x11 or base.to_i == 0x19 or base.to_i == 0x27 or base.to_i == 0x28 or base.to_i == 0x31 or base.to_i == 0x3e or base.to_i == 0x85)"
      has_did:
        value: "sid != 0x7f and (base.to_i == 0x22 or base.to_i == 0x2e or base.to_i == 0x2f) and (sid != 0x22 or _io.size >= 3)"
      is_text: { value: "has_did and resp.to_i == 1 and (did.to_i == 0xf190 or did.to_i == 0xf18c or did.to_i == 0xf195 or did.to_i == 0xf197)" }
      all_bytes: { pos: 0, size: _io.size }
      session: { value: sub, enum: session_type, if: base.to_i == 0x10 and has_sub }
      p2star: { value: p2_10ms * 10, if: sid == 0x50 and _io.size >= 6 }
    -nerka-text: "[{base:name}|{sid:hex}]{mark}[ {nrc:name} {nrc:hex}][ {session:name}| {sub:hex}][ {did:name} {did:hex}| {did:hex}][ {more_dids:sep=,}][ {rid:name} {rid:hex}| {rid:hex}][ P2 {p2} ms P2* {p2star} ms][ \"{text}\"][ {data}]"

enums:
  doip_type:
    0x0000: generic_nack
    0x0001: vehicle_id_req
    0x0002: vehicle_id_eid
    0x0003: vehicle_id_vin
    0x0004: announcement
    0x0005: routing_req
    0x0006: routing_resp
    0x0007: alive_req
    0x0008: alive_resp
    0x4001: entity_status_req
    0x4002: entity_status
    0x4003: power_mode_req
    0x4004: power_mode
    0x8001: diag
    0x8002: diag_ack
    0x8003: diag_nack
  nack_code:
    0x00: incorrect_pattern
    0x01: unknown_payload_type
    0x02: message_too_large
    0x03: out_of_memory
    0x04: invalid_length
  routing_code:
    0x00: unknown_source
    0x01: no_free_socket
    0x02: source_differs
    0x03: source_active
    0x04: missing_authentication
    0x05: rejected_confirmation
    0x06: unsupported_activation
    0x07: needs_tls
    0x10: success
    0x11: confirmation_required
  diag_nack_code:
    0x02: invalid_source
    0x03: unknown_target
    0x04: message_too_large
    0x05: out_of_memory
    0x06: target_unreachable
    0x07: unknown_network
    0x08: transport_error
  resp_kind:
    0: request
    1: positive
    2: negative
  service:
    0x10: DiagnosticSessionControl
    0x11: ECUReset
    0x14: ClearDiagnosticInformation
    0x19: ReadDTCInformation
    0x22: ReadDataByIdentifier
    0x23: ReadMemoryByAddress
    0x24: ReadScalingDataByIdentifier
    0x27: SecurityAccess
    0x28: CommunicationControl
    0x29: Authentication
    0x2a: ReadDataByPeriodicIdentifier
    0x2c: DynamicallyDefineDataIdentifier
    0x2e: WriteDataByIdentifier
    0x2f: InputOutputControlByIdentifier
    0x31: RoutineControl
    0x34: RequestDownload
    0x35: RequestUpload
    0x36: TransferData
    0x37: RequestTransferExit
    0x38: RequestFileTransfer
    0x3d: WriteMemoryByAddress
    0x3e: TesterPresent
    0x83: AccessTimingParameter
    0x84: SecuredDataTransmission
    0x85: ControlDTCSetting
    0x86: ResponseOnEvent
    0x87: LinkControl
  nrc:
    0x10: generalReject
    0x11: serviceNotSupported
    0x12: subFunctionNotSupported
    0x13: incorrectMessageLengthOrInvalidFormat
    0x14: responseTooLong
    0x21: busyRepeatRequest
    0x22: conditionsNotCorrect
    0x24: requestSequenceError
    0x25: noResponseFromSubnetComponent
    0x26: failurePreventsExecutionOfRequestedAction
    0x31: requestOutOfRange
    0x33: securityAccessDenied
    0x34: authenticationRequired
    0x35: invalidKey
    0x36: exceededNumberOfAttempts
    0x37: requiredTimeDelayNotExpired
    0x70: uploadDownloadNotAccepted
    0x71: transferDataSuspended
    0x72: generalProgrammingFailure
    0x73: wrongBlockSequenceCounter
    0x78: requestCorrectlyReceivedResponsePending
    0x7e: subFunctionNotSupportedInActiveSession
    0x7f: serviceNotSupportedInActiveSession
    0x81: rpmTooHigh
    0x83: engineIsRunning
    0x88: vehicleSpeedTooHigh
    0x92: voltageTooHigh
    0x93: voltageTooLow
  session_type:
    0x01: default
    0x02: programming
    0x03: extended
    0x04: safety
  # Common identifiers (ISO 14229-1 annex C); add your vehicle's.
  did:
    0xf180: bootSoftwareIdentification
    0xf181: applicationSoftwareIdentification
    0xf186: activeDiagnosticSession
    0xf187: sparePartNumber
    0xf188: ecuSoftwareNumber
    0xf189: ecuSoftwareVersion
    0xf18a: systemSupplierIdentifier
    0xf18b: ecuManufacturingDate
    0xf18c: ecuSerialNumber
    0xf190: vin
    0xf191: ecuHardwareNumber
    0xf192: supplierHardwareNumber
    0xf193: supplierHardwareVersion
    0xf194: supplierSoftwareNumber
    0xf195: supplierSoftwareVersion
    0xf197: systemName
  routine:
    0xff00: eraseMemory
    0xff01: checkProgrammingDependencies
-nerka:
  name: DOIP
  framing: { length: 8 + len }
  match: [ 13400 ]
  fields:
    ptype: { from: ptype, kind: name }
    sa: body.sa
    ta: body.ta
    vin: { from: body.announce.vin, else: body.vin_req }
    code: { from: body.rresp.code, else: { from: body.nack, else: body.ack.nack }, kind: name }
    sid: body.diag.uds.sid
    service: { from: body.diag.uds.base, kind: name }
    resp: { from: body.diag.uds.resp, kind: name }
    nrc: { from: body.diag.uds.nrc, kind: name }
    sub: body.diag.uds.sub
    spr: body.diag.uds.spr
    session: { from: body.diag.uds.session, kind: name }
    did: { from: body.diag.uds.did.to_i, kind: u64 }
    rid: { from: body.diag.uds.rid.to_i, kind: u64 }
    p2: body.diag.uds.p2
    p2star: body.diag.uds.p2star
    payload: { from: body, costly: true }
    uds: { from: body.diag.uds.all_bytes, render: hex, costly: true }
  # A UDS request and its answers: from the tester to the ECU and back,
  # for the same service. A pending answer (0x78) isn't the last; a
  # request whose positive answer is suppressed isn't paired.
  pair:
    request:
      if: "ptype.to_i == 0x8001 and body.diag.uds.resp.to_i == 0 and not body.diag.uds.spr"
      key: "body.diag.sa * 0x1000000 + body.diag.ta * 0x100 + body.diag.uds.base.to_i"
    answer:
      if: "ptype.to_i == 0x8001 and body.diag.uds.resp.to_i != 0"
      key: "body.diag.ta * 0x1000000 + body.diag.sa * 0x100 + body.diag.uds.base.to_i"
      last: "not (body.diag.uds.resp.to_i == 2 and body.diag.uds.nrc.to_i == 0x78)"
      outcome: { from: body.diag.uds.resp }
  level:
    from: severity
    map: { 2: error, 4: info, 5: debug }
  columns:
    - { name: ptype, width: 13 }
    - { name: sa, from: body.sa, render: hex, width: 7 }
    - { name: ta, from: body.ta, render: hex, width: 7 }
    - payload
