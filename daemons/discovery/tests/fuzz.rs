// SPDX-License-Identifier: GPL-3.0-or-later
//! A deterministic fuzz pass: random and mutated datagrams against a live responder. No panic, no
//! hang, no oversized reply, and the responder still answers a valid scan afterwards.
use freestar_discovery::host::Sources;
use freestar_discovery::protocol::{Fields, LineReader, handle_line};
use freestar_discovery::server::{bind, spawn};
use std::net::UdpSocket;
use std::sync::Arc;
use std::time::Duration;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

struct Fake;
impl Sources for Fake {
    fn read_fields(&self) -> Fields {
        Fields { sn: Some("SN1".into()), is_verified: true, ..Fields::default() }
    }
}

const SEEDS: &[&[u8]] = &[
    b"{\"id\":7,\"method\":\"scan_iscope\",\"params\":\"\"}\r\n",
    b"[{\"id\":1,\"method\":\"scan_iscope\"},{\"id\":2,\"method\":\"x\"}]\n",
    b"{\"method\":\"scan_iscope\"}\n",
    b"{\"id\":1,\"method\":5}\r",
    b"\r\n\r\n\r\n",
    b"[]\n",
    b"null\n",
];

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..rng.below(6) {
        match rng.below(6) {
            0 if !v.is_empty() => {
                let i = rng.below(v.len());
                v[i] = rng.next() as u8;
            }
            1 if !v.is_empty() => {
                let i = rng.below(v.len());
                v.truncate(i);
            }
            2 => {
                let i = rng.below(v.len() + 1);
                v.insert(i, rng.next() as u8);
            }
            3 => {
                let again = v.clone();
                v.extend_from_slice(&again);
            }
            4 => v.extend((0..rng.below(2000)).map(|_| rng.next() as u8)),
            _ => {
                let nest = rng.below(500);
                let mut deep = vec![b'['; nest];
                deep.extend(vec![b']'; nest]);
                deep.push(b'\n');
                v.extend(deep);
            }
        }
    }
    v.truncate(60_000);
    v
}

#[test]
fn pure_layer_never_panics() {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let mut reader = LineReader::new();
    for _ in 0..20_000 {
        let seed = SEEDS[rng.below(SEEDS.len())];
        let d = mutate(&mut rng, seed);
        for line in reader.feed(&d) {
            let _ = handle_line(&line);
        }
    }
}

#[test]
fn live_responder_survives_and_still_answers() {
    let srv = spawn(bind("127.0.0.1:0".parse().unwrap()).unwrap(), Arc::new(Fake)).unwrap();
    let c = UdpSocket::bind("127.0.0.1:0").unwrap();
    c.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
    let mut rng = Rng(0xDEADBEEFCAFEF00D);
    let mut buf = vec![0u8; 65_535];
    for _ in 0..1_500 {
        let seed = SEEDS[rng.below(SEEDS.len())];
        let _ = c.send_to(&mutate(&mut rng, seed), srv.addr);
        // Drain whatever came back so the client's queue never fills; nothing may exceed a datagram.
        while let Ok((n, _)) = c.recv_from(&mut buf) {
            assert!(n <= 65_507);
        }
    }
    // Reset the shared reader with a terminator, then ask for a real scan.
    c.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    c.send_to(b"\n", srv.addr).unwrap();
    let mut answered = false;
    for _ in 0..5 {
        c.send_to(SEEDS[0], srv.addr).unwrap();
        while let Ok((n, _)) = c.recv_from(&mut buf) {
            if String::from_utf8_lossy(&buf[..n]).contains("\"result\"") {
                answered = true;
            }
        }
        if answered {
            break;
        }
    }
    assert!(answered, "the responder stopped answering after the fuzz pass");
}
