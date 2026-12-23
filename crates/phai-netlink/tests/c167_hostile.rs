//! Item 167 (part 1): Adversarial netlink messages — lying lengths, deeply nested attributes,
//! and 1M-round release fuzzing.

use phai_netlink::*;

#[test]
fn c167_01_netlink_lying_lengths_rejected() {
    // Message length < header (16 bytes).
    let mut short = [0u8; 16];
    short[0..4].copy_from_slice(&4u32.to_ne_bytes());
    assert!(Messages::new(&short).next().is_some_and(|r| r.is_err()));

    // Message length > buffer length.
    let mut over = [0u8; 20];
    over[0..4].copy_from_slice(&1024u32.to_ne_bytes());
    assert!(Messages::new(&over).next().is_some_and(|r| r.is_err()));

    // Attribute with lying length 0 or past end.
    let mut bad_attr = [0u8; 8];
    bad_attr[0..2].copy_from_slice(&0u16.to_ne_bytes());
    assert!(Attrs::new(&bad_attr).next().is_some_and(|r| r.is_err()));
    bad_attr[0..2].copy_from_slice(&64u16.to_ne_bytes());
    assert!(Attrs::new(&bad_attr).next().is_some_and(|r| r.is_err()));
}

#[test]
fn c167_02_deeply_nested_attributes_never_panic_or_loop() {
    // Build 128 levels of nested attributes.
    let mut cur = vec![0u8; 4];
    for i in 0..128u16 {
        let len = (4 + cur.len()) as u16;
        let mut next = Vec::with_capacity(len as usize);
        next.extend_from_slice(&len.to_ne_bytes());
        next.extend_from_slice(&(NLA_F_NESTED | (i & 0x0F)).to_ne_bytes());
        next.extend_from_slice(&cur);
        cur = next;
    }
    let mut p = cur.as_slice();
    let mut depth = 0usize;
    while depth < 256 {
        match Attrs::new(p).next() {
            Some(Ok(a)) => {
                p = a.data;
                depth += 1;
            }
            _ => break,
        }
    }
    assert_eq!(depth, 128);
}

/// What netlink(7) says a buffer of messages is, written apart from the crate: each `nlmsg_len` at least
/// the 16-byte header and within the bytes left, the next at NLMSG_ALIGN(len); fewer than 16 bytes left
/// end the buffer; a bad length ends it with an error.
fn oracle_messages(buf: &[u8]) -> Vec<Result<(u32, u16, Vec<u8>), ()>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while buf.len() - pos >= 16 {
        let rest = &buf[pos..];
        let len = u32::from_ne_bytes(rest[0..4].try_into().unwrap());
        let kind = u16::from_ne_bytes(rest[4..6].try_into().unwrap());
        if (len as usize) < 16 || len as usize > rest.len() {
            out.push(Err(()));
            break;
        }
        out.push(Ok((len, kind, rest[16..len as usize].to_vec())));
        pos = (pos + ((len as usize + 3) & !3)).min(buf.len());
    }
    out
}

/// Attributes the same way (`rta_len` at least 4, within the bytes left, next at RTA_ALIGN); fewer than
/// 4 bytes left are padding when all zero and an error otherwise.
fn oracle_attrs(buf: &[u8]) -> Vec<Result<(u16, bool, Vec<u8>), ()>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let rest = &buf[pos..];
        if rest.len() < 4 {
            if rest.iter().any(|&b| b != 0) {
                out.push(Err(()));
            }
            break;
        }
        let len = u16::from_ne_bytes([rest[0], rest[1]]) as usize;
        let kind = u16::from_ne_bytes([rest[2], rest[3]]);
        if len < 4 || len > rest.len() {
            out.push(Err(()));
            break;
        }
        out.push(Ok((kind & NLA_TYPE_MASK, kind & NLA_F_NESTED != 0, rest[4..len].to_vec())));
        pos = (pos + ((len + 3) & !3)).min(buf.len());
    }
    out
}

#[test]
fn c167_03_fuzz_netlink_messages_and_attrs_against_the_spec() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let mut seed = 0xC167_0003_CAFE_BABEu64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut buf = [0u8; 160];
    let (mut msgs_ok, mut msgs_err, mut attrs_ok, mut attrs_err) = (0usize, 0usize, 0usize, 0usize);
    for _ in 0..rounds {
        let len = (next() % 161) as usize;
        for b in &mut buf[..len] {
            *b = next() as u8;
        }
        // Most rounds chain lengths that are true (or nearly), so the walk goes deep.
        let mut at = 0usize;
        while at + 16 <= len && (next() & 7) != 0 {
            let left = len - at;
            let l = match next() % 8 {
                0 => next() as u32 % 16,             // shorter than a header
                1 => (left + 1 + (next() % 8) as usize) as u32, // past the end
                _ => (16 + next() as usize % (left - 15)) as u32,
            };
            buf[at..at + 4].copy_from_slice(&l.to_ne_bytes());
            at += ((l as usize).max(16) + 3) & !3;
        }
        let got: Vec<_> = Messages::new(&buf[..len])
            .map(|r| r.map(|m| (m.header.len, m.header.kind, m.payload.to_vec())).map_err(|_| ()))
            .collect();
        let want = oracle_messages(&buf[..len]);
        assert_eq!(got, want, "messages of {:?}", &buf[..len]);
        msgs_ok += want.iter().filter(|r| r.is_ok()).count();
        msgs_err += want.iter().filter(|r| r.is_err()).count();

        let mut at = 0usize;
        while at + 4 <= len && (next() & 7) != 0 {
            let left = len - at;
            let l = match next() % 8 {
                0 => (next() % 4) as u16,
                1 => (left + 1) as u16,
                _ => (4 + next() as usize % (left - 3)) as u16,
            };
            buf[at..at + 2].copy_from_slice(&l.to_ne_bytes());
            at += ((l as usize).max(4) + 3) & !3;
        }
        let got: Vec<_> = Attrs::new(&buf[..len])
            .map(|r| r.map(|a| (a.kind, a.nested, a.data.to_vec())).map_err(|_| ()))
            .collect();
        let want = oracle_attrs(&buf[..len]);
        assert_eq!(got, want, "attrs of {:?}", &buf[..len]);
        attrs_ok += want.iter().filter(|r| r.is_ok()).count();
        attrs_err += want.iter().filter(|r| r.is_err()).count();
    }
    // The rounds reached both sides: whole messages and attributes, and lying ones.
    if rounds >= 1_000 {
        assert!(msgs_ok > rounds / 2 && msgs_err > rounds / 20, "{msgs_ok} {msgs_err}");
        assert!(attrs_ok > rounds && attrs_err > rounds / 20, "{attrs_ok} {attrs_err}");
    }
}
