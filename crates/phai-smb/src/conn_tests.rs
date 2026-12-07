//! A client written here from the same specifications signs in to the server, start to end,
//! for each dialect. Both sides are Phai's, so this checks the flow and the bookkeeping; the
//! reference is Windows' own client (server/HANDOFF.md).

use super::*;
use crate::der::put;
use crate::negotiate::ctx;
use crate::ntlm::{flag, gss_mic, nt_hash, ntowfv2, rc4, utf16};
use crate::wire::u32_at;
use phai_crypto::md::hmac_md5;
use std::sync::atomic::{AtomicU8, Ordering};

fn rng(b: &mut [u8]) {
    static N: AtomicU8 = AtomicU8::new(1);
    for x in b {
        *x = N.fetch_add(7, Ordering::Relaxed);
    }
}

fn server() -> Connection {
    let mut users = HashMap::new();
    users.insert("somchai".to_string(), nt_hash("ไผ่-2026"));
    Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users }), rng)
}

fn send(c: &mut Connection, m: &[u8]) -> Vec<u8> {
    match c.handle(m) {
        Out::Send(r) => r,
        Out::Close => panic!("closed"),
    }
}

fn status_of(r: &[u8]) -> u32 {
    Header::parse(r).unwrap().status
}

fn negotiate_req(dialects: &[u16]) -> Vec<u8> {
    let h = Header { command: cmd::NEGOTIATE, credits: 1, ..Header::default() };
    let mut b = 36u16.to_le_bytes().to_vec();
    b.extend_from_slice(&(dialects.len() as u16).to_le_bytes());
    b.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
    b.extend_from_slice(&[0x11; 16]);
    let ctx_at = b.len();
    b.extend_from_slice(&[0; 8]);
    for d in dialects {
        b.extend_from_slice(&d.to_le_bytes());
    }
    if dialects.contains(&dialect::SMB311) {
        while (HEADER + b.len()) % 8 != 0 {
            b.push(0);
        }
        let off = (HEADER + b.len()) as u32;
        b[ctx_at..ctx_at + 4].copy_from_slice(&off.to_le_bytes());
        b[ctx_at + 4..ctx_at + 6].copy_from_slice(&2u16.to_le_bytes());
        // PREAUTH: type 1, length 38: count 1, salt 32, SHA-512, salt
        let mut pre = vec![1u8, 0, 38, 0, 0, 0, 0, 0, 1, 0, 32, 0, 1, 0];
        pre.extend_from_slice(&[0x77; 32]);
        b.extend_from_slice(&pre);
        while (HEADER + b.len()) % 8 != 0 {
            b.push(0);
        }
        // SIGNING: GMAC then CMAC
        b.extend_from_slice(&[ctx::SIGNING as u8, 0, 6, 0, 0, 0, 0, 0, 2, 0, 2, 0, 1, 0]);
    }
    wire::message(&h, &b)
}

fn setup_req(sid: u64, id: u64, blob: &[u8]) -> Vec<u8> {
    let h = Header { command: cmd::SESSION_SETUP, credits: 1, message_id: id, session_id: sid, ..Header::default() };
    let mut b = 25u16.to_le_bytes().to_vec();
    b.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    b.extend_from_slice(&((HEADER + 24) as u16).to_le_bytes());
    b.extend_from_slice(&(blob.len() as u16).to_le_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(blob);
    wire::message(&h, &b)
}

fn sec_of(r: &[u8]) -> Vec<u8> {
    let off = u16_at(r, HEADER + 4).unwrap() as usize;
    let len = u16_at(r, HEADER + 6).unwrap() as usize;
    r[off..off + len].to_vec()
}

const CFLAGS: u32 = flag::UNICODE | flag::NTLM | flag::KEY_EXCH | flag::N128 | flag::EXTENDED_SESSIONSECURITY | flag::SIGN | flag::VERSION;

/// The client's AUTHENTICATE answering `challenge` with `password`; and the key it chose.
fn authenticate(neg: &[u8], challenge: &[u8], user: &str, password: &str) -> (Vec<u8>, [u8; 16]) {
    let sc = &challenge[24..32];
    let info_len = u16_at(challenge, 40).unwrap() as usize;
    let info_off = u32_at(challenge, 44).unwrap() as usize;
    let info = &challenge[info_off..info_off + info_len - 4]; // without MsvAvEOL
    let av = [info, &[6, 0, 4, 0, 2, 0, 0, 0], &[0, 0, 0, 0]].concat();
    let temp = [&[1u8, 1, 0, 0, 0, 0, 0, 0][..], &[3; 8], &[0xcc; 8], &[0; 4], &av, &[0; 4]].concat();
    let owf = ntowfv2(&nt_hash(password), user, "");
    let proof = hmac_md5(&owf, &[sc, &temp].concat());
    let base = hmac_md5(&owf, &proof);
    let key = [0x5a; 16];
    let sealed = rc4(&base, &key);
    let nt = [&proof[..], &temp].concat();
    let build = |mic: [u8; 16]| {
        let parts = [vec![], nt.clone(), vec![], utf16(user), utf16("PC"), sealed.clone()];
        let mut m = b"NTLMSSP\0\x03\0\0\0".to_vec();
        let mut at = 88u32;
        for p in &parts {
            m.extend_from_slice(&(p.len() as u16).to_le_bytes());
            m.extend_from_slice(&(p.len() as u16).to_le_bytes());
            m.extend_from_slice(&at.to_le_bytes());
            at += p.len() as u32;
        }
        m.extend_from_slice(&CFLAGS.to_le_bytes());
        m.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 15]);
        m.extend_from_slice(&mic);
        for p in &parts {
            m.extend_from_slice(p);
        }
        m
    };
    let mic = hmac_md5(&key, &[neg, challenge, &build([0; 16])].concat());
    (build(mic), key)
}

/// Signs in as `user` with `password` on `dialects`: the server's last answer, the client's
/// signer (made on its own side), and the session id.
fn sign_in(c: &mut Connection, dialects: &[u16], user: &str, password: &str) -> (Vec<u8>, Signer, u64) {
    let nreq = negotiate_req(dialects);
    let nresp = send(c, &nreq);
    assert_eq!(status_of(&nresp), status::SUCCESS);
    let d = u16_at(&nresp, HEADER + 4).unwrap();
    let mut pre = Preauth::default();
    pre.add(&nreq);
    pre.add(&nresp);
    // round 1: SPNEGO NegTokenInit with NTLM's NEGOTIATE
    let neg = [&b"NTLMSSP\0\x01\0\0\0"[..], &CFLAGS.to_le_bytes(), &[0; 24]].concat();
    let mech_list = put(0x30, &put(0x06, der::OID_NTLMSSP));
    let init = put(0x60, &[put(0x06, der::OID_SPNEGO), put(0xa0, &put(0x30, &[put(0xa0, &mech_list), put(0xa2, &put(0x04, &neg))].concat()))].concat());
    let r1q = setup_req(0, 1, &init);
    let r1 = send(c, &r1q);
    assert_eq!(status_of(&r1), status::MORE_PROCESSING_REQUIRED);
    let sid = Header::parse(&r1).unwrap().session_id;
    assert_ne!(sid, 0);
    pre.add(&r1q);
    pre.add(&r1);
    let sec1 = sec_of(&r1);
    let Some(Token::Resp { token: Some(ch), .. }) = der::parse_client(&sec1) else { panic!("no challenge") };
    let ch = ch.to_vec();
    // round 2: AUTHENTICATE and the mechListMIC
    let (auth, key) = authenticate(&neg, &ch, user, password);
    let mic = gss_mic(&key, CFLAGS, false, 0, &mech_list);
    let resp = put(0xa1, &put(0x30, &[put(0xa2, &put(0x04, &auth)), put(0xa3, &put(0x04, &mic))].concat()));
    let r2q = setup_req(sid, 2, &resp);
    pre.add(&r2q);
    let r2 = send(c, &r2q);
    let alg = match d {
        dialect::SMB311 => sign::AES_GMAC,
        x if x >= dialect::SMB30 => sign::AES_CMAC,
        _ => sign::HMAC_SHA256,
    };
    let signer = Signer::new(d, alg, &key, &pre.0);
    if status_of(&r2) == status::SUCCESS {
        // the server's mechListMIC, by the client's own reckoning
        let sec2 = sec_of(&r2);
        let Some(Token::Resp { mic: Some(m), state: Some(0), .. }) = der::parse_client(&sec2) else { panic!("no server MIC") };
        assert_eq!(m, &gss_mic(&key, CFLAGS, true, 0, &mech_list)[..]);
    }
    (r2, signer, sid)
}

fn echo(sid: u64, id: u64, signer: Option<&Signer>) -> Vec<u8> {
    let mut m = wire::message(&Header { command: cmd::ECHO, credits: 1, message_id: id, session_id: sid, ..Header::default() }, &[4, 0, 0, 0]);
    if let Some(s) = signer {
        s.sign(&mut m);
    }
    m
}

#[test]
fn signs_in_on_every_dialect_and_signs_its_answers() {
    for dialects in [&[0x0202, 0x0210, 0x0300, 0x0302, 0x0311][..], &[0x0300, 0x0302], &[0x0202, 0x0210]] {
        let mut c = server();
        let (r2, signer, sid) = sign_in(&mut c, dialects, "Somchai", "ไผ่-2026");
        assert_eq!(status_of(&r2), status::SUCCESS, "{dialects:x?}");
        assert!(signer.verify(&r2), "{dialects:x?}: the final SESSION_SETUP is signed with the key both sides made");
        assert!(c.events.iter().any(|e| e.contains("Somchai signed in")));
        // a signed ECHO: a signed answer
        let r = send(&mut c, &echo(sid, 3, Some(&signer)));
        assert_eq!(status_of(&r), status::SUCCESS);
        assert!(signer.verify(&r));
        // unsigned, or signed with another key: refused
        assert_eq!(status_of(&send(&mut c, &echo(sid, 4, None))), status::ACCESS_DENIED);
        let other = Signer { alg: signer.alg, key: [1; 16] };
        assert_eq!(status_of(&send(&mut c, &echo(sid, 5, Some(&other)))), status::ACCESS_DENIED);
        // no shares until ส3
        let mut tc = wire::message(&Header { command: cmd::TREE_CONNECT, credits: 1, message_id: 6, session_id: sid, ..Header::default() }, &[9, 0, 0, 0, 0, 0, 0, 0, 0]);
        signer.sign(&mut tc);
        assert_eq!(status_of(&send(&mut c, &tc)), status::BAD_NETWORK_NAME);
        // two ECHOs in one compound: two answers, the first padded to 8 and pointing at the next
        let mut a = echo(sid, 7, None);
        a.extend_from_slice(&[0; 4]);
        a[20..24].copy_from_slice(&72u32.to_le_bytes());
        signer.sign(&mut a);
        let mut b = echo(sid, 8, None);
        signer.sign(&mut b);
        let both = send(&mut c, &[a, b].concat());
        let first = Header::parse(&both).unwrap();
        assert_eq!((first.message_id, first.next_command), (7, 72));
        assert!(signer.verify(&both[..72]) && signer.verify(&both[72..]));
        // LOGOFF: then the session is gone
        let mut lo = wire::message(&Header { command: cmd::LOGOFF, credits: 1, message_id: 9, session_id: sid, ..Header::default() }, &[4, 0, 0, 0]);
        signer.sign(&mut lo);
        assert_eq!(status_of(&send(&mut c, &lo)), status::SUCCESS);
        assert_eq!(status_of(&send(&mut c, &echo(sid, 10, Some(&signer)))), status::USER_SESSION_DELETED);
    }
}

#[test]
fn who_is_refused() {
    let mut c = server();
    let (r2, _, sid) = sign_in(&mut c, &[0x0311], "somchai", "wrong");
    assert_eq!(status_of(&r2), status::LOGON_FAILURE);
    assert_eq!(status_of(&send(&mut c, &echo(sid, 3, None))), status::USER_SESSION_DELETED, "a refused session is forgotten");
    assert!(c.events.iter().any(|e| e.contains("WrongPassword")));
    // a person not in the list, with any password
    let mut c = server();
    let (r2, _, _) = sign_in(&mut c, &[0x0311], "root", "ไผ่-2026");
    assert_eq!(status_of(&r2), status::LOGON_FAILURE);
}

#[test]
fn what_ends_a_connection() {
    // anything but NEGOTIATE first
    let mut c = server();
    assert_eq!(c.handle(&echo(0, 0, None)), Out::Close);
    // a second NEGOTIATE
    let mut c = server();
    send(&mut c, &negotiate_req(&[0x0311]));
    assert_eq!(c.handle(&negotiate_req(&[0x0311])), Out::Close);
    // not SMB2 at all, or a message saying it came from a server
    assert_eq!(server().handle(b"GET / HTTP/1.1\r\n\r\n"), Out::Close);
    let mut m = negotiate_req(&[0x0311]);
    m[16] |= 1;
    assert_eq!(server().handle(&m), Out::Close);
    // a compound whose next message points outside it
    let mut c = server();
    let mut n = negotiate_req(&[0x0311]);
    n[20..24].copy_from_slice(&0x1000u32.to_le_bytes());
    assert_eq!(c.handle(&n), Out::Close);
}
