//! A made-up diagnostic session as a pcap: two ECUs announce themselves
//! over UDP, a tester opens DoIP over TCP to each and sends UDS requests;
//! the answers include pending responses (0x78), refusals, a request that
//! is never answered and one whose answer is suppressed; at the end the
//! tester asks for vehicle identification over UDP and ECU A answers from
//! port 13400 to the tester's port (a reply). Every address,
//! VIN and number is invented. For examples/protocols/doip.ksy's tests
//! (core/tests/doip_ksy.rs includes this file) and the user guide.
//!
//!     cargo run -p nerka-core --example gen_doip -- doip.pcap
//!     nerka --protocol examples/protocols/doip.ksy filter 'proto == DOIP AND level >= ERROR' doip.pcap

/// The tester's logical address, and the two ECUs'.
pub const TESTER: u16 = 0x0e80;
pub const ECU_A: u16 = 0x1001;
pub const ECU_B: u16 = 0x1002;
pub const VIN: &[u8; 17] = b"TSTVIN00000000042";

/// The session's start: 2026-03-02 10:00:00 UTC.
const START: u64 = 1_772_445_600_000_000;

#[allow(dead_code)]
fn main() -> std::io::Result<()> {
    let Some(out) = std::env::args().nth(1) else {
        eprintln!("usage: gen_doip OUT.pcap");
        std::process::exit(2);
    };
    let bytes = capture();
    std::fs::write(&out, &bytes)?;
    eprintln!("wrote {out}: {} bytes", bytes.len());
    Ok(())
}

/// A DoIP message: header and payload.
pub fn doip(ptype: u16, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![2, 0xfd];
    v.extend_from_slice(&ptype.to_be_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// A diagnostic message from `sa` to `ta` with UDS `uds`.
pub fn diag(sa: u16, ta: u16, uds: &[u8]) -> Vec<u8> {
    let mut p = sa.to_be_bytes().to_vec();
    p.extend_from_slice(&ta.to_be_bytes());
    p.extend_from_slice(uds);
    doip(0x8001, &p)
}

/// The ECU's acknowledgement of a diagnostic message (positive, `code` 0;
/// else a NACK).
fn ack(sa: u16, ta: u16, code: u8, previous: &[u8]) -> Vec<u8> {
    let mut p = sa.to_be_bytes().to_vec();
    p.extend_from_slice(&ta.to_be_bytes());
    p.push(code);
    p.extend_from_slice(&previous[..previous.len().min(4)]);
    doip(if code == 0 { 0x8002 } else { 0x8003 }, &p)
}

/// Frames of a capture: (µs since the epoch, Ethernet frame).
struct Capture {
    frames: Vec<(u64, Vec<u8>)>,
    now: u64,
}

/// One direction of a TCP connection: its addresses, ports and next
/// sequence number.
struct Way {
    src: [u8; 4],
    dst: [u8; 4],
    sport: u16,
    dport: u16,
    seq: u32,
}

impl Capture {
    fn after(&mut self, ms: u64) -> u64 {
        self.now += ms * 1000;
        self.now
    }

    fn ip(&mut self, src: [u8; 4], dst: [u8; 4], proto: u8, body: &[u8]) {
        let mut f = vec![0x02, 0, 0, 0, 0, 1, 0x02, 0, 0, 0, 0, 2, 0x08, 0x00, 0x45, 0];
        f.extend_from_slice(&((20 + body.len()) as u16).to_be_bytes());
        f.extend_from_slice(&[0, 0, 0x40, 0, 64, proto, 0, 0]);
        f.extend_from_slice(&src);
        f.extend_from_slice(&dst);
        f.extend_from_slice(body);
        self.frames.push((self.now, f));
    }

    fn udp(&mut self, src: [u8; 4], dst: [u8; 4], port: u16, payload: &[u8]) {
        self.udp_ports(src, dst, port, port, payload);
    }

    fn udp_ports(&mut self, src: [u8; 4], dst: [u8; 4], sport: u16, dport: u16, payload: &[u8]) {
        let mut u = sport.to_be_bytes().to_vec();
        u.extend_from_slice(&dport.to_be_bytes());
        u.extend_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
        u.extend_from_slice(&[0, 0]);
        u.extend_from_slice(payload);
        self.ip(src, dst, 17, &u);
    }

    fn tcp(&mut self, w: &mut Way, flags: u8, payload: &[u8]) {
        let mut t = w.sport.to_be_bytes().to_vec();
        t.extend_from_slice(&w.dport.to_be_bytes());
        t.extend_from_slice(&w.seq.to_be_bytes());
        t.extend_from_slice(&1u32.to_be_bytes());
        t.extend_from_slice(&[5 << 4, flags, 0xff, 0xff, 0, 0, 0, 0]);
        t.extend_from_slice(payload);
        let syn = u32::from(flags & 0x02 != 0);
        w.seq = w.seq.wrapping_add(payload.len() as u32 + syn);
        self.ip(w.src, w.dst, 6, &t);
    }

    fn pcap(&self) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&0xa1b2_c3d4u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&4u16.to_le_bytes());
        for x in [0u32, 0, 65535, 1] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        for (us, f) in &self.frames {
            for x in [(us / 1_000_000) as u32, (us % 1_000_000) as u32, f.len() as u32, f.len() as u32] {
                v.extend_from_slice(&x.to_le_bytes());
            }
            v.extend_from_slice(f);
        }
        v
    }
}

/// An open DoIP connection from the tester to one ECU.
struct Link {
    to: Way,
    back: Way,
    ecu: u16,
}

impl Link {
    fn open(c: &mut Capture, ecu_ip: [u8; 4], ecu: u16, sport: u16) -> Link {
        let tester = [10, 0, 0, 1];
        let mut to = Way { src: tester, dst: ecu_ip, sport, dport: 13400, seq: 1000 };
        let mut back = Way { src: ecu_ip, dst: tester, sport: 13400, dport: sport, seq: 5000 };
        c.tcp(&mut to, 0x02, &[]);
        c.after(1);
        c.tcp(&mut back, 0x12, &[]);
        Link { to, back, ecu }
    }

    /// The tester sends UDS `req`; the ECU acknowledges it.
    fn ask(&mut self, c: &mut Capture, req: &[u8]) {
        c.after(20);
        c.tcp(&mut self.to, 0x18, &diag(TESTER, self.ecu, req));
        c.after(1);
        c.tcp(&mut self.back, 0x18, &ack(self.ecu, TESTER, 0, req));
    }

    /// The ECU answers `ms` later.
    fn answer(&mut self, c: &mut Capture, ms: u64, resp: &[u8]) {
        c.after(ms);
        c.tcp(&mut self.back, 0x18, &diag(self.ecu, TESTER, resp));
    }
}

/// The session, as pcap bytes.
pub fn capture() -> Vec<u8> {
    let mut c = Capture { frames: Vec::new(), now: START };
    let (ip_a, ip_b) = ([10, 0, 0, 20], [10, 0, 0, 21]);
    for (ip, ecu) in [(ip_a, ECU_A), (ip_b, ECU_B)] {
        let mut a = VIN.to_vec();
        a.extend_from_slice(&ecu.to_be_bytes());
        a.extend_from_slice(&[0x02, 0, 0, 0, 0, ecu as u8]);
        a.extend_from_slice(&[0; 6]);
        a.extend_from_slice(&[0, 0]);
        c.udp(ip, [255, 255, 255, 255], 13400, &doip(0x0004, &a));
        c.after(5);
    }

    // ECU A: routing activation, then a session of requests.
    let mut l = Link::open(&mut c, ip_a, ECU_A, 50123);
    c.after(2);
    let mut req = TESTER.to_be_bytes().to_vec();
    req.extend_from_slice(&[0, 0, 0, 0, 0]);
    c.tcp(&mut l.to, 0x18, &doip(0x0005, &req));
    let mut resp = TESTER.to_be_bytes().to_vec();
    resp.extend_from_slice(&ECU_A.to_be_bytes());
    resp.extend_from_slice(&[0x10, 0, 0, 0, 0]);
    c.after(3);
    c.tcp(&mut l.back, 0x18, &doip(0x0006, &resp));

    l.ask(&mut c, &[0x10, 0x03]);
    l.answer(&mut c, 12, &[0x50, 0x03, 0x00, 0x32, 0x01, 0xf4]);
    l.ask(&mut c, &[0x27, 0x01]);
    l.answer(&mut c, 15, &[0x67, 0x01, 0x12, 0x34, 0x56, 0x78]);
    l.ask(&mut c, &[0x27, 0x02, 0xde, 0xad, 0xbe, 0xef]);
    l.answer(&mut c, 18, &[0x7f, 0x27, 0x35]);
    l.ask(&mut c, &[0x27, 0x02, 0xed, 0xcb, 0xa9, 0x87]);
    l.answer(&mut c, 17, &[0x67, 0x02]);
    // Pending, then the answer.
    l.ask(&mut c, &[0x22, 0xf1, 0x90]);
    l.answer(&mut c, 40, &[0x7f, 0x22, 0x78]);
    let mut vin = vec![0x62, 0xf1, 0x90];
    vin.extend_from_slice(VIN);
    l.answer(&mut c, 80, &vin);
    // Two identifiers asked at once; the answer split over two segments.
    l.ask(&mut c, &[0x22, 0xf1, 0x87, 0xf1, 0x89]);
    let mut two = vec![0x62, 0xf1, 0x87];
    two.extend_from_slice(b"PN-0001");
    two.extend_from_slice(&[0xf1, 0x89, 0x01, 0x02, 0x03]);
    let msg = diag(ECU_A, TESTER, &two);
    c.after(14);
    c.tcp(&mut l.back, 0x18, &msg[..11]);
    c.after(1);
    c.tcp(&mut l.back, 0x18, &msg[11..]);
    // A routine that takes long: three pending answers.
    l.ask(&mut c, &[0x31, 0x01, 0xff, 0x00]);
    for _ in 0..3 {
        l.answer(&mut c, 1000, &[0x7f, 0x31, 0x78]);
    }
    l.answer(&mut c, 700, &[0x71, 0x01, 0xff, 0x00, 0x00]);
    // Tester present, its answer suppressed.
    l.ask(&mut c, &[0x3e, 0x80]);
    // Refused.
    l.ask(&mut c, &[0x2e, 0xf1, 0x90, b'X']);
    l.answer(&mut c, 9, &[0x7f, 0x2e, 0x22]);
    // Never answered.
    l.ask(&mut c, &[0x22, 0xf1, 0x95]);
    c.after(2000);
    // Two requests and an answer in one segment each way.
    let both = [diag(TESTER, ECU_A, &[0x19, 0x02, 0xff]), diag(TESTER, ECU_A, &[0x11, 0x01])].concat();
    c.tcp(&mut l.to, 0x18, &both);
    l.answer(&mut c, 30, &[0x59, 0x02, 0xff, 0x01, 0x23, 0x45, 0x2f]);
    l.answer(&mut c, 50, &[0x51, 0x01]);

    // ECU B: a request to an address it doesn't know.
    let mut l = Link::open(&mut c, ip_b, ECU_B, 50124);
    c.after(10);
    let bad = diag(TESTER, 0x7777, &[0x22, 0xf1, 0x90]);
    c.tcp(&mut l.to, 0x18, &bad);
    c.after(2);
    c.tcp(&mut l.back, 0x18, &ack(0x7777, TESTER, 0x03, &[0x22, 0xf1, 0x90]));

    // Vehicle identification over UDP: asked from the tester's port,
    // answered from 13400 to it.
    c.after(100);
    c.udp_ports([10, 0, 0, 1], [255, 255, 255, 255], 52000, 13400, &doip(0x0001, &[]));
    c.after(4);
    let mut a = VIN.to_vec();
    a.extend_from_slice(&ECU_A.to_be_bytes());
    a.extend_from_slice(&[0x02, 0, 0, 0, 0, ECU_A as u8]);
    a.extend_from_slice(&[0; 6]);
    a.extend_from_slice(&[0, 0]);
    c.udp_ports(ip_a, [10, 0, 0, 1], 13400, 52000, &doip(0x0004, &a));
    c.pcap()
}
