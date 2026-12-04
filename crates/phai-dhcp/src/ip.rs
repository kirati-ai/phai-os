//! IPv4 (RFC 791) and UDP (RFC 768) headers around a DHCP message, for the packet socket a
//! client must use before it has an address: the kernel will not hand a UDP socket a packet sent
//! to an address the interface does not hold yet, and many servers send the OFFER that way
//! (RFC 2131 4.1 lets them when the broadcast bit is clear, and some do even when it is set).

use std::net::Ipv4Addr;

/// The Internet checksum (RFC 1071): the ones' complement of the ones' complement sum of 16-bit words.
pub fn checksum(parts: &[&[u8]]) -> u16 {
    let mut sum: u32 = 0;
    let mut odd: Option<u8> = None;
    for p in parts {
        for &b in p.iter() {
            match odd.take() {
                Some(hi) => sum += u16::from_be_bytes([hi, b]) as u32,
                None => odd = Some(b),
            }
        }
    }
    if let Some(hi) = odd {
        sum += u16::from_be_bytes([hi, 0]) as u32;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn pseudo(src: Ipv4Addr, dst: Ipv4Addr, udp_len: u16) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0..4].copy_from_slice(&src.octets());
    p[4..8].copy_from_slice(&dst.octets());
    p[9] = 17;
    p[10..12].copy_from_slice(&udp_len.to_be_bytes());
    p
}

/// An IPv4 packet holding one UDP datagram.
pub fn udp_packet(src: Ipv4Addr, dst: Ipv4Addr, sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
    let udp_len = (8 + payload.len()) as u16;
    let total = 20 + udp_len;
    let mut ip = [0u8; 20];
    ip[0] = 0x45; // version 4, 5 words
    ip[1] = 0x10; // low delay, as BOOTP clients have sent
    ip[2..4].copy_from_slice(&total.to_be_bytes());
    ip[8] = 64; // TTL
    ip[9] = 17; // UDP
    ip[12..16].copy_from_slice(&src.octets());
    ip[16..20].copy_from_slice(&dst.octets());
    let c = checksum(&[&ip]);
    ip[10..12].copy_from_slice(&c.to_be_bytes());
    let mut udp = [0u8; 8];
    udp[0..2].copy_from_slice(&sport.to_be_bytes());
    udp[2..4].copy_from_slice(&dport.to_be_bytes());
    udp[4..6].copy_from_slice(&udp_len.to_be_bytes());
    let mut c = checksum(&[&pseudo(src, dst, udp_len), &udp, payload]);
    if c == 0 {
        c = 0xffff; // RFC 768: a computed zero is sent as all ones
    }
    udp[6..8].copy_from_slice(&c.to_be_bytes());
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&ip);
    out.extend_from_slice(&udp);
    out.extend_from_slice(payload);
    out
}

/// A UDP datagram out of an IPv4 packet, after both checksums: (source, destination port,
/// payload). None for anything else, a fragment, or a bad checksum.
pub fn parse_udp(p: &[u8]) -> Option<(Ipv4Addr, u16, &[u8])> {
    if p.len() < 28 || p[0] >> 4 != 4 || p[9] != 17 {
        return None;
    }
    let ihl = (p[0] & 0xf) as usize * 4;
    let total = u16::from_be_bytes([p[2], p[3]]) as usize;
    if ihl < 20 || total > p.len() || total < ihl + 8 {
        return None;
    }
    // More fragments, or an offset: not reassembled here (a DHCP message fits one frame).
    if u16::from_be_bytes([p[6], p[7]]) & 0x3fff != 0 {
        return None;
    }
    if checksum(&[&p[..ihl]]) != 0 {
        return None;
    }
    let src = Ipv4Addr::new(p[12], p[13], p[14], p[15]);
    let dst = Ipv4Addr::new(p[16], p[17], p[18], p[19]);
    let u = &p[ihl..total];
    let dport = u16::from_be_bytes([u[2], u[3]]);
    let ulen = u16::from_be_bytes([u[4], u[5]]) as usize;
    if ulen < 8 || ulen > u.len() {
        return None;
    }
    let sum = u16::from_be_bytes([u[6], u[7]]);
    if sum != 0 && checksum(&[&pseudo(src, dst, ulen as u16), &u[..ulen]]) != 0 {
        return None;
    }
    Some((src, dport, &u[8..ulen]))
}
