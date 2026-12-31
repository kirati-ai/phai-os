//! The answer to a packet a rule rejects (docs/kernel-filter.md 7): a TCP RST as a closed port gives
//! (RFC 9293 3.10.7.1), or "port unreachable" (RFC 792 type 3 code 3; RFC 4443 3.1 type 1 code 4).
//! Never an answer to an answer: no RST for a RST, no ICMP error about an ICMP error (RFC 1122 3.2.2,
//! RFC 4443 2.4 e), none to or from a multicast or broadcast or unspecified address.

use crate::rules::{tcp, Family, Packet, ICMP, ICMPV6, TCP};
use alloc::vec::Vec;

/// RFC 1071's sum, folded and inverted, over the pieces as one run of bytes.
pub fn checksum(pieces: &[&[u8]]) -> u16 {
    let mut sum: u32 = 0;
    let mut odd: Option<u8> = None;
    for piece in pieces {
        for &b in piece.iter() {
            match odd.take() {
                Some(h) => sum += u16::from_be_bytes([h, b]) as u32,
                None => odd = Some(b),
            }
            if sum > 0xffff_0000 {
                sum = (sum & 0xffff) + (sum >> 16);
            }
        }
    }
    if let Some(h) = odd {
        sum += u16::from_be_bytes([h, 0]) as u32;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// May an error be sent about a packet from `src` to `dst`?
fn answerable(family: Family, src: &[u8; 16], dst: &[u8; 16]) -> bool {
    match family {
        Family::V4 => {
            let bad = |a: &[u8; 16]| a[0] == 0 || a[0] >= 224 || a[0] == 127;
            !bad(src) && !bad(dst)
        }
        Family::V6 => {
            let unspecified = |a: &[u8; 16]| a.iter().all(|b| *b == 0);
            let loopback = |a: &[u8; 16]| a[..15].iter().all(|b| *b == 0) && a[15] == 1;
            !unspecified(src) && src[0] != 0xff && dst[0] != 0xff && !loopback(src)
        }
    }
}

/// The IP header of the answer (no options), for a body of `len` bytes going back to where `p` came from.
fn ip_header(p: &Packet, proto: u8, len: usize, out: &mut Vec<u8>) {
    match p.family {
        Family::V4 => {
            let total = (20 + len) as u16;
            let mut h = [0u8; 20];
            h[0] = 0x45;
            h[2..4].copy_from_slice(&total.to_be_bytes());
            h[6] = 0x40; // don't fragment
            h[8] = 64;
            h[9] = proto;
            h[12..16].copy_from_slice(&p.dst[..4]);
            h[16..20].copy_from_slice(&p.src[..4]);
            let c = checksum(&[&h]);
            h[10..12].copy_from_slice(&c.to_be_bytes());
            out.extend_from_slice(&h);
        }
        Family::V6 => {
            out.extend_from_slice(&[0x60, 0, 0, 0]);
            out.extend_from_slice(&(len as u16).to_be_bytes());
            out.push(proto);
            out.push(64);
            out.extend_from_slice(&p.dst);
            out.extend_from_slice(&p.src);
        }
    }
}

/// The pseudo-header of TCP and ICMPv6 checksums, for an answer to `p` (its addresses swapped).
fn pseudo(p: &Packet, proto: u8, len: usize) -> Vec<u8> {
    let mut ph = Vec::with_capacity(40);
    match p.family {
        Family::V4 => {
            ph.extend_from_slice(&p.dst[..4]);
            ph.extend_from_slice(&p.src[..4]);
            ph.extend_from_slice(&[0, proto]);
            ph.extend_from_slice(&(len as u16).to_be_bytes());
        }
        Family::V6 => {
            ph.extend_from_slice(&p.dst);
            ph.extend_from_slice(&p.src);
            ph.extend_from_slice(&(len as u32).to_be_bytes());
            ph.extend_from_slice(&[0, 0, 0, proto]);
        }
    }
    ph
}

/// The ICMP error (RFC 792) from `ours` to who sent the IPv4 datagram that begins with `head` (its header and eight bytes more): `kind`
/// and `code`, `rest` the message's second word. None: none may be sent about it.
pub(crate) fn error(ours: [u8; 4], head: &[u8], kind: u8, code: u8, rest: [u8; 4]) -> Option<Vec<u8>> {
    let mut p = Packet::blank(crate::Dir::In, Family::V4);
    p.src[..4].copy_from_slice(head.get(12..16)?);
    p.dst[..4].copy_from_slice(head.get(16..20)?);
    let l4 = (head[0] & 0x0f) as usize * 4;
    // RFC 1122 3.2.2: never about an ICMP error.
    if !answerable(Family::V4, &p.src, &p.dst) || head[9] == ICMP && !matches!(head.get(l4)?, 0 | 8 | 13..=18) {
        return None;
    }
    p.dst[..4].copy_from_slice(&ours);
    let mut m = Vec::with_capacity(8 + head.len());
    m.extend_from_slice(&[kind, code, 0, 0]);
    m.extend_from_slice(&rest);
    m.extend_from_slice(head);
    let c = checksum(&[&m]);
    m[2..4].copy_from_slice(&c.to_be_bytes());
    let mut out = Vec::with_capacity(20 + m.len());
    ip_header(&p, ICMP, m.len(), &mut out);
    out.extend_from_slice(&m);
    Some(out)
}

/// The datagram that answers `p` (read from `bytes`), or None when none may be sent.
pub fn answer(p: &Packet, bytes: &[u8]) -> Option<Vec<u8>> {
    if !answerable(p.family, &p.src, &p.dst) || p.end > bytes.len() {
        return None;
    }
    let mut out = Vec::new();
    if p.proto == TCP {
        if p.tcp_flags & tcp::RST != 0 {
            return None;
        }
        // RFC 9293 3.10.7.1: with an ACK, <SEQ=SEG.ACK><CTL=RST>; without, <SEQ=0><ACK=SEG.SEQ+SEG.LEN><CTL=RST,ACK>
        let (seq, ack, flags) = if p.tcp_flags & tcp::ACK != 0 {
            (p.tcp_ack, 0, tcp::RST)
        } else {
            (0, p.tcp_seq.wrapping_add(p.tcp_seg_len), tcp::RST | tcp::ACK)
        };
        let mut t = [0u8; 20];
        t[0..2].copy_from_slice(&p.dport.to_be_bytes());
        t[2..4].copy_from_slice(&p.sport.to_be_bytes());
        t[4..8].copy_from_slice(&seq.to_be_bytes());
        t[8..12].copy_from_slice(&ack.to_be_bytes());
        t[12] = 5 << 4;
        t[13] = flags;
        let c = checksum(&[&pseudo(p, TCP, 20), &t]);
        t[16..18].copy_from_slice(&c.to_be_bytes());
        ip_header(p, TCP, 20, &mut out);
        out.extend_from_slice(&t);
        return Some(out);
    }
    if p.has_icmp {
        let error = match p.family {
            Family::V4 => !matches!(p.icmp_type, 0 | 8 | 13 | 14 | 15 | 16 | 17 | 18),
            Family::V6 => p.icmp_type < 128,
        };
        if error {
            return None;
        }
    }
    match p.family {
        Family::V4 => {
            // RFC 792: the header and the first 64 bits of the datagram's data
            let quote = &bytes[..(p.l4 + 8).min(p.end)];
            let mut m = Vec::with_capacity(8 + quote.len());
            m.extend_from_slice(&[3, 3, 0, 0, 0, 0, 0, 0]);
            m.extend_from_slice(quote);
            let c = checksum(&[&m]);
            m[2..4].copy_from_slice(&c.to_be_bytes());
            ip_header(p, ICMP, m.len(), &mut out);
            out.extend_from_slice(&m);
        }
        Family::V6 => {
            // RFC 4443 2.4 c: as much of the packet as fits in the minimum MTU, 1280
            let quote = &bytes[..p.end.min(1280 - 40 - 8)];
            let mut m = Vec::with_capacity(8 + quote.len());
            m.extend_from_slice(&[1, 4, 0, 0, 0, 0, 0, 0]);
            m.extend_from_slice(quote);
            let c = checksum(&[&pseudo(p, ICMPV6, m.len()), &m]);
            m[2..4].copy_from_slice(&c.to_be_bytes());
            ip_header(p, ICMPV6, m.len(), &mut out);
            out.extend_from_slice(&m);
        }
    }
    Some(out)
}
