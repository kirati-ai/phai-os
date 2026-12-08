//! srvsvc on the pipe, checked against C706 and [MS-SRVS] byte by byte where the bytes are
//! written out by hand here, and through a reader of its own elsewhere.

use super::*;

const LSARPC: [u8; 16] = [0x78, 0x57, 0x34, 0x12, 0x34, 0x12, 0xcd, 0xab, 0xef, 0x00, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab];
const NDR64: [u8; 16] = [0x33, 0x05, 0x71, 0x71, 0xba, 0xbe, 0x37, 0x49, 0x83, 0x19, 0xb5, 0xdb, 0xef, 0x9c, 0xcc, 0x36];

fn pdu(kind: u8, flags: u8, call: u32, body: &[u8]) -> Vec<u8> {
    let mut p = vec![5, 0, kind, flags, 0x10, 0, 0, 0];
    p.extend_from_slice(&((16 + body.len()) as u16).to_le_bytes());
    p.extend_from_slice(&[0, 0]);
    p.extend_from_slice(&call.to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A bind as Windows sends it: contexts of (id, abstract syntax, transfer syntaxes).
fn bind(recv: u16, ctxs: &[(u16, Syntax, &[Syntax])]) -> Vec<u8> {
    let mut b = 4280u16.to_le_bytes().to_vec();
    b.extend_from_slice(&recv.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&[ctxs.len() as u8, 0, 0, 0]);
    for (id, abs, ts) in ctxs {
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&[ts.len() as u8, 0]);
        b.extend_from_slice(&abs.0);
        b.extend_from_slice(&abs.1.to_le_bytes());
        for t in *ts {
            b.extend_from_slice(&t.0);
            b.extend_from_slice(&t.1.to_le_bytes());
        }
    }
    pdu(11, 3, 1, &b)
}

fn request(call: u32, ctx: u16, opnum: u16, stub: &[u8], flags: u8) -> Vec<u8> {
    let mut b = (stub.len() as u32).to_le_bytes().to_vec();
    b.extend_from_slice(&ctx.to_le_bytes());
    b.extend_from_slice(&opnum.to_le_bytes());
    b.extend_from_slice(stub);
    pdu(0, flags, call, &b)
}

fn host(n: usize) -> Host {
    let mut shares = vec![ShareEntry { name: "Docs".into(), kind: STYPE_DISKTREE, remark: "เอกสารของสำนักงาน".into() }];
    shares.extend((1..n).map(|k| ShareEntry { name: format!("share{k}"), kind: STYPE_DISKTREE, remark: format!("folder {k}") }));
    Host { name: "phai-server".into(), comment: "Phai Server".into(), shares }
}

fn bound(recv: u16) -> Pipe {
    let mut p = Pipe::new();
    p.write(&bind(recv, &[(0, SRVSVC, &[NDR])]), &host(1)).unwrap();
    p.read(usize::MAX).unwrap();
    p
}

/// The stub of every response fragment waiting, joined; and how many fragments there were.
fn answer(p: &mut Pipe) -> (Vec<u8>, usize) {
    let (mut stub, mut n) = (Vec::new(), 0);
    while let Some((m, more)) = p.read(usize::MAX) {
        assert!(!more);
        assert_eq!(m[2], 2, "a response: {m:?}");
        assert_eq!(u16::from_le_bytes([m[8], m[9]]) as usize, m.len());
        assert_eq!(m[3] & 1 != 0, n == 0, "FIRST_FRAG on the first only");
        stub.extend_from_slice(&m[24..]);
        n += 1;
        if m[3] & 2 != 0 {
            break;
        }
    }
    (stub, n)
}

fn ndr_string(s: &str) -> Vec<u8> {
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let mut b = Vec::new();
    for v in [u.len() as u32, 0, u.len() as u32] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for x in u {
        b.extend_from_slice(&x.to_le_bytes());
    }
    while b.len() % 4 != 0 {
        b.push(0);
    }
    b
}

/// NetrShareEnum's stub: ServerName `\\phai-server`, the level, an empty container, no
/// preference, a resume handle (as Windows' net view sends it).
fn enum_stub(level: u32, resume: Option<u32>) -> Vec<u8> {
    let mut b = 0x0002_0000u32.to_le_bytes().to_vec();
    b.extend(ndr_string(r"\\phai-server"));
    for v in [level, level, 0x0002_0004, 0, 0, u32::MAX] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    match resume {
        Some(r) => [0x0002_0008, r].iter().for_each(|v| b.extend_from_slice(&v.to_le_bytes())),
        None => b.extend_from_slice(&0u32.to_le_bytes()),
    }
    b
}

#[test]
fn a_bind_takes_srvsvc_over_ndr_only() {
    let mut p = Pipe::new();
    // Windows offers NDR, NDR64 and bind-time negotiation, each in its own context
    let features: Syntax = ([0x2c, 0x1c, 0xb7, 0x6c, 0x12, 0x98, 0x40, 0x45, 3, 0, 0, 0, 0, 0, 0, 0], 1);
    p.write(&bind(4280, &[(0, SRVSVC, &[NDR]), (1, SRVSVC, &[(NDR64, 1)]), (2, SRVSVC, &[features]), (3, (LSARPC, 0), &[NDR])]), &host(1)).unwrap();
    let (a, more) = p.read(usize::MAX).unwrap();
    assert!(!more);
    // the header: 5.0, bind_ack, one fragment, little-endian, its length, call 1
    assert_eq!(&a[..4], &[5, 0, 12, 3]);
    assert_eq!(&a[4..8], &[0x10, 0, 0, 0]);
    assert_eq!(u16::from_le_bytes([a[8], a[9]]) as usize, a.len());
    assert_eq!(&a[12..16], &1u32.to_le_bytes());
    // max_xmit, max_recv 4280; an association group of our own
    assert_eq!(&a[16..20], &[0xb8, 0x10, 0xb8, 0x10]);
    assert_ne!(&a[20..24], &[0, 0, 0, 0]);
    // the pipe's name, 13 bytes with its NUL, then padding to 4: 26 + 13 = 39 -> 40
    assert_eq!(&a[24..26], &[13, 0]);
    assert_eq!(&a[26..39], b"\\PIPE\\srvsvc\0");
    assert_eq!(a[39], 0);
    assert_eq!(&a[40..44], &[4, 0, 0, 0]);
    let results: Vec<(u16, u16, Syntax)> = (0..4).map(|k| {
        let r = &a[44 + k * 24..68 + k * 24];
        (u16::from_le_bytes([r[0], r[1]]), u16::from_le_bytes([r[2], r[3]]), syntax(&r[4..]))
    }).collect();
    assert_eq!(results[0], (0, 0, NDR), "srvsvc over NDR: accepted");
    assert_eq!(results[1], (2, 2, ([0; 16], 0)), "NDR64: transfer syntax not supported");
    assert_eq!((results[2].0, results[2].1), (3, 0), "bind-time features: acknowledged, none kept");
    assert_eq!(results[3], (2, 1, ([0; 16], 0)), "lsarpc: abstract syntax not supported");
    assert_eq!(a.len(), 44 + 4 * 24);
    // a call on the refused context is not answered by srvsvc
    p.write(&request(2, 3, 15, &enum_stub(1, None), 3), &host(1)).unwrap();
    let f = p.read(usize::MAX).unwrap().0;
    assert_eq!((f[2], u32::from_le_bytes(f[24..28].try_into().unwrap())), (3, fault::UNK_IF));
    // alter_context: no pipe name, the same results
    let mut alter = bind(4280, &[(5, SRVSVC, &[NDR])]);
    alter[2] = 14;
    p.write(&alter, &host(1)).unwrap();
    let a = p.read(usize::MAX).unwrap().0;
    assert_eq!((a[2], &a[24..26], &a[28..32]), (15, &[0u8, 0][..], &[1u8, 0, 0, 0][..]));
    assert_eq!(u16::from_le_bytes([a[32], a[33]]), 0);
}

/// Every byte written out by hand from C706 14 and [MS-SRVS] 2.2.4.25: level 0, only IPC$.
#[test]
fn the_share_list_is_ndr() {
    let mut p = bound(4280);
    p.write(&request(2, 0, 15, &enum_stub(0, None), 3), &Host { name: "x".into(), comment: String::new(), shares: vec![] }).unwrap();
    let (stub, n) = answer(&mut p);
    assert_eq!(n, 1);
    let mut want = Vec::new();
    for v in [0u32, 0, 0x2_0000, 1, 0x2_0004, 1, 0x2_0008] {
        want.extend_from_slice(&v.to_le_bytes());
    }
    want.extend(ndr_string("IPC$"));
    for v in [1u32, 0, 0] {
        want.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(stub, want);
}

/// A reader of SHARE_INFO_1 written apart from the one in rpc.rs: the shares, then what follows
/// them (TotalEntries, the resume handle's pointer and value, the status), as u32s.
fn read_level1(stub: &[u8]) -> (Vec<(String, u32, String)>, Vec<u32>) {
    let u = |at: usize| u32::from_le_bytes(stub[at..at + 4].try_into().unwrap());
    assert_eq!((u(0), u(4)), (1, 1));
    assert_ne!(u(8), 0);
    let n = u(12) as usize;
    assert_ne!(u(16), 0);
    assert_eq!(u(20) as usize, n);
    let mut at = 24 + n * 12;
    let mut text = || {
        let len = u(at) as usize;
        assert_eq!((u(at + 4), u(at + 8) as usize), (0, len));
        let units: Vec<u16> = stub[at + 12..at + 12 + len * 2].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(units.last(), Some(&0));
        at = (at + 12 + len * 2).div_ceil(4) * 4;
        String::from_utf16(&units[..len - 1]).unwrap()
    };
    let mut v = Vec::new();
    for k in 0..n {
        let name = text();
        let remark = text();
        v.push((name, u(24 + k * 12 + 4), remark));
    }
    (v, (at..stub.len()).step_by(4).map(u).collect())
}

#[test]
fn the_shares_come_in_fragments_the_client_takes() {
    // 120 shares at level 1 make a stub far over 1024: fragments of at most 1024
    let h = host(120);
    let mut p = bound(1024);
    // the request in two fragments, each written in pieces
    let stub = enum_stub(1, Some(0));
    let (a, b) = stub.split_at(20);
    let (r1, r2) = (request(7, 0, 15, a, 1), request(7, 0, 15, b, 2));
    for piece in r1.chunks(5).chain(r2.chunks(7)) {
        p.write(piece, &h).unwrap();
    }
    let mut frags = Vec::new();
    while let Some((m, _)) = p.read(usize::MAX) {
        assert!(m.len() <= 1024);
        assert!(m.len() == 1024 || m[3] & 2 != 0, "only the last one short");
        frags.push(m.clone());
    }
    assert!(frags.len() > 3, "{}", frags.len());
    assert!(frags.iter().all(|f| (f[24..].len()) % 8 == 0 || f[3] & 2 != 0));
    let stub: Vec<u8> = frags.iter().flat_map(|f| f[24..].to_vec()).collect();
    // alloc_hint: what is left from this fragment on
    assert_eq!(u32::from_le_bytes(frags[0][16..20].try_into().unwrap()) as usize, stub.len());
    let (list, tail) = read_level1(&stub);
    assert_eq!(list.len(), 121);
    // TotalEntries, the resume handle (a pointer, the count read), success
    assert_eq!((tail[0], tail[1] != 0, tail[2], tail[3], tail.len()), (121, true, 121, 0, 4));
    assert_eq!(list[0], ("Docs".into(), STYPE_DISKTREE, "เอกสารของสำนักงาน".into()));
    assert_eq!(list[120], ("IPC$".into(), STYPE_IPC_SPECIAL, "IPC Service".into()));
    // read in small pieces: the rest of a message waits for the next read
    p.write(&request(8, 0, 15, &enum_stub(1, None), 3), &host(1)).unwrap();
    let (first, more) = p.read(30).unwrap();
    assert!(more && first.len() == 30);
    let (rest, more) = p.read(usize::MAX).unwrap();
    assert!(!more);
    let (list, tail) = read_level1(&[&first[24..], &rest[..]].concat());
    assert_eq!((list.len(), tail), (2, vec![2, 0, 0]), "no resume handle asked: a null pointer");
}

#[test]
fn levels_with_paths_and_unknown_calls_are_refused() {
    let mut p = bound(4280);
    for (level, want) in [(2u32, werr::ACCESS_DENIED), (502, werr::ACCESS_DENIED), (7, werr::INVALID_LEVEL)] {
        p.write(&request(3, 0, 15, &enum_stub(level, None), 3), &host(2)).unwrap();
        let (s, _) = answer(&mut p);
        let u = |at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap());
        assert_eq!((u(0), u(8), u(12), u(16), u(20), s.len()), (level, 0, 0, 0, want, 24), "level {level}");
    }
    // NetrShareEnumSticky (36): the same list without IPC$
    p.write(&request(6, 0, 36, &enum_stub(1, None), 3), &host(2)).unwrap();
    let (list, tail) = read_level1(&answer(&mut p).0);
    assert_eq!(list.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Docs", "share1"]);
    assert_eq!(tail, vec![2, 0, 0]);
    // an opnum srvsvc does not answer: a fault, op range error
    p.write(&request(4, 0, 9, &[0; 8], 3), &host(1)).unwrap();
    let f = p.read(usize::MAX).unwrap().0;
    assert_eq!((f[2], u32::from_le_bytes(f[24..28].try_into().unwrap())), (3, fault::OP_RNG_ERROR));
    // a stub cut short: a fault, never a panic
    p.write(&request(5, 0, 15, &enum_stub(1, None)[..9], 3), &host(1)).unwrap();
    assert_eq!(p.read(usize::MAX).unwrap().0[2], 3);
    // not DCE/RPC 5.0 at all: the pipe is broken
    assert!(p.write(&[4, 0, 0, 3, 0x10, 0, 0, 0, 16, 0, 0, 0, 1, 0, 0, 0], &host(1)).is_err());
    assert!(Pipe::new().write(&vec![5; 70 * 1024], &host(1)).is_err(), "no PDU grows past 64 KiB");
    // a fragment that never ends is bounded too
    let mut p = bound(4280);
    let big = vec![0u8; 4000];
    let mut faulted = false;
    for k in 0..40 {
        p.write(&request(9, 0, 15, &big, if k == 0 { 1 } else { 0 }), &host(1)).unwrap();
        faulted |= p.read(usize::MAX).is_some_and(|m| m.0[2] == 3);
    }
    assert!(faulted, "past 64 KiB of stub");
}

#[test]
fn one_share_and_the_server_are_told() {
    let mut p = bound(4280);
    let get = |name: &str, level: u32| {
        let mut b = 0u32.to_le_bytes().to_vec();
        b.extend(ndr_string(name));
        b.extend_from_slice(&level.to_le_bytes());
        b
    };
    p.write(&request(2, 0, 16, &get("docs", 1), 3), &host(1)).unwrap();
    let (s, _) = answer(&mut p);
    let u = |at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap());
    assert_eq!((u(0), u(12)), (1, STYPE_DISKTREE));
    assert!(u(4) != 0 && u(8) != 0 && u(16) != 0);
    let mut want = Vec::new();
    want.extend(ndr_string("Docs"));
    want.extend(ndr_string("เอกสารของสำนักงาน"));
    assert_eq!(&s[20..s.len() - 4], &want[..], "the name as the share spells it");
    assert_eq!(u(s.len() - 4), 0);
    for (name, level, status) in [("sales", 1, werr::NET_NAME_NOT_FOUND), ("Docs", 502, werr::ACCESS_DENIED), ("Docs", 3, werr::INVALID_LEVEL)] {
        p.write(&request(3, 0, 16, &get(name, level), 3), &host(1)).unwrap();
        let (s, _) = answer(&mut p);
        assert_eq!(s, [level.to_le_bytes(), [0; 4], status.to_le_bytes()].concat(), "{name} {level}");
    }
    p.write(&request(4, 0, 16, &get("Docs", 1005), 3), &host(1)).unwrap();
    assert_eq!(answer(&mut p).0.len(), 16);
    // the server, level 101: NT, version 6.1, its name in capitals and its comment
    let mut b = 0u32.to_le_bytes().to_vec();
    b.extend_from_slice(&101u32.to_le_bytes());
    p.write(&request(5, 0, 21, &b, 3), &host(1)).unwrap();
    let (s, _) = answer(&mut p);
    let u = |at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap());
    assert_eq!((u(0), u(8), u(16), u(20), u(24)), (101, 500, 6, 1, 0x8803));
    let mut want = Vec::new();
    want.extend(ndr_string("PHAI-SERVER"));
    want.extend(ndr_string("Phai Server"));
    assert_eq!(&s[32..s.len() - 4], &want[..]);
}
