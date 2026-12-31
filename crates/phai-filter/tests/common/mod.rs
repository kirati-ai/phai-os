//! What the tests share: a deterministic generator and datagrams written byte by byte from the RFCs.
#![allow(dead_code)]

pub mod random;

use phai_filter::reject::checksum;
use phai_filter::rules::{ICMP, ICMPV6, TCP, UDP};

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub fn chance(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
    pub fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
}

pub fn rounds(default: usize) -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

#[derive(Clone, Copy, Debug)]
pub enum Ip {
    V4([u8; 4]),
    V6([u8; 16]),
}

pub fn v6(s: &str) -> [u8; 16] {
    let a: std::net::Ipv6Addr = s.parse().unwrap();
    a.octets()
}

/// An IP datagram around a transport body; the transport checksum is filled in where `ck` is (if any).
pub fn ip(src: Ip, dst: Ip, proto: u8, hop: u8, mut body: Vec<u8>, ck: Option<usize>) -> Vec<u8> {
    let pseudo = |len: usize| -> Vec<u8> {
        match (src, dst) {
            (Ip::V4(s), Ip::V4(d)) => {
                let mut p = s.to_vec();
                p.extend_from_slice(&d);
                p.extend_from_slice(&[0, proto]);
                p.extend_from_slice(&(len as u16).to_be_bytes());
                p
            }
            (Ip::V6(s), Ip::V6(d)) => {
                let mut p = s.to_vec();
                p.extend_from_slice(&d);
                p.extend_from_slice(&(len as u32).to_be_bytes());
                p.extend_from_slice(&[0, 0, 0, proto]);
                p
            }
            _ => panic!("one family"),
        }
    };
    if let Some(at) = ck {
        let with_pseudo = proto != ICMP;
        let c = if with_pseudo { checksum(&[&pseudo(body.len()), &body]) } else { checksum(&[&body]) };
        // RFC 768: a UDP sum of zero is written as all ones; zero says there is none.
        let c = if proto == UDP && c == 0 { 0xffff } else { c };
        body[at..at + 2].copy_from_slice(&c.to_be_bytes());
    }
    let mut out = Vec::new();
    match (src, dst) {
        (Ip::V4(s), Ip::V4(d)) => {
            let mut h = [0u8; 20];
            h[0] = 0x45;
            h[2..4].copy_from_slice(&((20 + body.len()) as u16).to_be_bytes());
            h[8] = hop;
            h[9] = proto;
            h[12..16].copy_from_slice(&s);
            h[16..20].copy_from_slice(&d);
            let c = checksum(&[&h]);
            h[10..12].copy_from_slice(&c.to_be_bytes());
            out.extend_from_slice(&h);
        }
        (Ip::V6(s), Ip::V6(d)) => {
            out.extend_from_slice(&[0x60, 0, 0, 0]);
            out.extend_from_slice(&(body.len() as u16).to_be_bytes());
            out.push(proto);
            out.push(hop);
            out.extend_from_slice(&s);
            out.extend_from_slice(&d);
        }
        _ => panic!("one family"),
    }
    out.extend_from_slice(&body);
    out
}

#[allow(clippy::too_many_arguments)]
pub fn tcp(src: Ip, dst: Ip, sport: u16, dport: u16, seq: u32, ack: u32, flags: u8, data: &[u8]) -> Vec<u8> {
    let mut t = vec![0u8; 20];
    t[0..2].copy_from_slice(&sport.to_be_bytes());
    t[2..4].copy_from_slice(&dport.to_be_bytes());
    t[4..8].copy_from_slice(&seq.to_be_bytes());
    t[8..12].copy_from_slice(&ack.to_be_bytes());
    t[12] = 5 << 4;
    t[13] = flags;
    t[14..16].copy_from_slice(&65535u16.to_be_bytes());
    t.extend_from_slice(data);
    ip(src, dst, TCP, 64, t, Some(16))
}

pub fn udp(src: Ip, dst: Ip, sport: u16, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = vec![0u8; 8];
    u[0..2].copy_from_slice(&sport.to_be_bytes());
    u[2..4].copy_from_slice(&dport.to_be_bytes());
    u[4..6].copy_from_slice(&((8 + data.len()) as u16).to_be_bytes());
    u.extend_from_slice(data);
    ip(src, dst, UDP, 64, u, Some(6))
}

/// ICMP (IPv4) or ICMPv6 (IPv6): type, code, the 4 bytes after the checksum, then `rest`.
pub fn icmp(src: Ip, dst: Ip, hop: u8, kind: u8, code: u8, word: [u8; 4], rest: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, code, 0, 0];
    m.extend_from_slice(&word);
    m.extend_from_slice(rest);
    let proto = if matches!(src, Ip::V4(_)) { ICMP } else { ICMPV6 };
    ip(src, dst, proto, hop, m, Some(2))
}

/// Does the datagram's every checksum hold (IPv4 header, and TCP, UDP, ICMP, ICMPv6)?
pub fn checksums_hold(b: &[u8]) -> bool {
    let (proto, l4, pseudo): (u8, &[u8], Vec<u8>) = if b[0] >> 4 == 4 {
        if checksum(&[&b[..20]]) != 0 {
            return false;
        }
        let len = b.len() - 20;
        let mut p = b[12..20].to_vec();
        p.extend_from_slice(&[0, b[9]]);
        p.extend_from_slice(&(len as u16).to_be_bytes());
        (b[9], &b[20..], p)
    } else {
        let mut p = b[8..40].to_vec();
        p.extend_from_slice(&((b.len() - 40) as u32).to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, b[6]]);
        (b[6], &b[40..], p)
    };
    if proto == ICMP { checksum(&[l4]) == 0 } else { checksum(&[&pseudo, l4]) == 0 }
}

/// A TCP segment with a window and options (padded with NOPs to a multiple of 4).
#[allow(clippy::too_many_arguments)]
pub fn tcp_opt(src: Ip, dst: Ip, sport: u16, dport: u16, seq: u32, ack: u32, flags: u8, window: u16, opts: &[u8], data: &[u8]) -> Vec<u8> {
    let mut o = opts.to_vec();
    while !o.len().is_multiple_of(4) {
        o.push(1);
    }
    let mut t = vec![0u8; 20];
    t[0..2].copy_from_slice(&sport.to_be_bytes());
    t[2..4].copy_from_slice(&dport.to_be_bytes());
    t[4..8].copy_from_slice(&seq.to_be_bytes());
    t[8..12].copy_from_slice(&ack.to_be_bytes());
    t[12] = (((20 + o.len()) / 4) << 4) as u8;
    t[13] = flags;
    t[14..16].copy_from_slice(&window.to_be_bytes());
    t.extend_from_slice(&o);
    t.extend_from_slice(data);
    ip(src, dst, phai_filter::rules::TCP, 64, t, Some(16))
}
