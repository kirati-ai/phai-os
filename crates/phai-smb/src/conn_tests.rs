//! A client written here from the same specifications signs in to the server, start to end,
//! for each dialect. Both sides are Phai's, so this checks the flow and the bookkeeping; the
//! reference is Windows' own client (server/HANDOFF.md).

use super::*;
use crate::der::put;
use crate::negotiate::ctx;
use crate::ntlm::{flag, gss_mic, nt_hash, ntowfv2, rc4, utf16};
use crate::share::class;
use crate::wire::{u32_at, u64_at};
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
    Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users, shares: vec![], access: Box::new(|_, _| crate::share::Access::None), ids: Box::new(|_| None), locks: Default::default(), tries: Default::default(), encrypt: false }), rng)
}

fn send(c: &mut Connection, m: &[u8]) -> Vec<u8> {
    match c.handle(m) {
        Out::Send(r) => r,
        Out::Close => panic!("closed"),
        Out::Nothing => Vec::new(),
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
        assert!(c.events.iter().any(|e| e.contains("somchai signed in")));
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

// ---------------------------------------------------------------- ส3: shares and files

/// The person every test signs in as acts as uid 20001, gid 19999 (`ids` below), as phaid's
/// directory gives an office person. On Linux the server becomes them for each file
/// (conn_files.rs `as_person`), so a test run as root gives them its folder, as an office's shared
/// folder is theirs to use; files the test makes later are given to them the same way.
/// Elsewhere, or not run as root (chown is refused), nothing changes.
pub(crate) fn give_to_person(root: &std::path::Path) {
    #[cfg(target_os = "linux")]
    {
        fn walk(p: &std::path::Path) {
            let _ = std::os::unix::fs::lchown(p, Some(20001), Some(19999));
            if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
                for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                    walk(&e.path());
                }
            }
        }
        walk(root);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = root;
}

fn file_server(root: &std::path::Path) -> Connection {
    give_to_person(root);
    let mut users = HashMap::new();
    users.insert("somchai".to_string(), nt_hash("ไผ่-2026"));
    let shares = vec![crate::share::ShareDef { name: "Docs".into(), dir: root.join("docs"), remark: "เอกสาร".into() }, crate::share::ShareDef { name: "sales".into(), dir: root.join("sales"), remark: "ฝ่ายขาย".into() }];
    let access = Box::new(|u: &str, s: &str| match (u, s) {
        ("somchai", "Docs") => crate::share::Access::Write,
        ("somchai", "sales") => crate::share::Access::Read,
        _ => crate::share::Access::None,
    });
    Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users, shares, access, ids: Box::new(|_| Some((20001, 19999, vec![19999]))), locks: Default::default(), tries: Default::default(), encrypt: false }), rng)
}

/// A signed request of `command` with `body` (offsets in it counted from the header's start).
fn req(signer: &Signer, command: u16, sid: u64, tid: u32, id: u64, body: &[u8]) -> Vec<u8> {
    let mut m = wire::message(&Header { command, credits: 1, message_id: id, session_id: sid, tree_id: tid, flags: flags::SIGNED, ..Header::default() }, body);
    signer.sign(&mut m);
    m
}

fn tree_req(path: &str) -> Vec<u8> {
    let p = crate::share::utf16(path);
    let mut b = vec![9, 0, 0, 0];
    b.extend_from_slice(&((HEADER + 8) as u16).to_le_bytes());
    b.extend_from_slice(&(p.len() as u16).to_le_bytes());
    b.extend_from_slice(&p);
    b
}

fn create_req(name: &str, access: u32, disposition: u32, options: u32) -> Vec<u8> {
    let n = crate::share::utf16(name);
    let mut b = 57u16.to_le_bytes().to_vec();
    b.extend_from_slice(&[0; 22]);
    b.extend_from_slice(&access.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // attributes
    b.extend_from_slice(&7u32.to_le_bytes()); // share: read, write, delete
    b.extend_from_slice(&disposition.to_le_bytes());
    b.extend_from_slice(&options.to_le_bytes());
    b.extend_from_slice(&((HEADER + 56) as u16).to_le_bytes());
    b.extend_from_slice(&(n.len() as u16).to_le_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&n);
    if n.is_empty() {
        b.push(0);
    }
    b
}

fn fid_body(at: usize, total: usize, fid: &[u8], prefix: &[u8]) -> Vec<u8> {
    let mut b = prefix.to_vec();
    b.resize(at, 0);
    b.extend_from_slice(fid);
    b.resize(total.max(at + 16), 0);
    b
}

#[test]
fn a_share_used_start_to_end() {
    let root = std::env::temp_dir().join(format!("phai-smb-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs").join("ปี 2569")).unwrap();
    std::fs::create_dir_all(root.join("sales")).unwrap();
    std::fs::write(root.join("sales").join("ราคา.txt"), "100 บาท").unwrap();
    let mut c = file_server(&root);
    let (r, s, sid) = sign_in(&mut c, &[0x0300, 0x0311], "somchai", "ไผ่-2026");
    assert_eq!(status_of(&r), status::SUCCESS);
    let mut id = 10;
    let mut ask = |c: &mut Connection, command: u16, tid: u32, body: &[u8]| {
        id += 1;
        let a = send(c, &req(&s, command, sid, tid, id, body));
        assert!(s.verify(&a), "every answer signed");
        a
    };

    // the shares: one to write, one to read, one not there; IPC$ as a pipe
    let t = ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\docs"));
    assert_eq!(status_of(&t), status::SUCCESS);
    let tid = Header::parse(&t).unwrap().tree_id;
    assert_eq!((t[HEADER + 2], u32_at(&t, HEADER + 12).unwrap()), (1, 0x001f_01ff), "a disk, all rights");
    let ro = Header::parse(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\SALES"))).unwrap().tree_id;
    assert_eq!(status_of(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\nope"))), status::BAD_NETWORK_NAME);
    let ipc = ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\IPC$"));
    assert_eq!((status_of(&ipc), ipc[HEADER + 2]), (status::SUCCESS, 2));

    // a new file in a Thai folder: made, written, read back
    let cr = ask(&mut c, cmd::CREATE, tid, &create_req("ปี 2569\\รายงาน.txt", 0x0012_019f, 2, 0x40));
    assert_eq!(status_of(&cr), status::SUCCESS);
    assert_eq!(u32_at(&cr, HEADER + 4), Some(2), "created");
    let fid = cr[HEADER + 64..HEADER + 80].to_vec();
    let data = "สวัสดีปีใหม่ ".repeat(1000);
    let mut w = 49u16.to_le_bytes().to_vec();
    w.extend_from_slice(&((HEADER + 48) as u16).to_le_bytes());
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&0u64.to_le_bytes());
    w.extend_from_slice(&fid);
    w.resize(48, 0);
    w.extend_from_slice(data.as_bytes());
    let wr = ask(&mut c, cmd::WRITE, tid, &w);
    assert_eq!((status_of(&wr), u32_at(&wr, HEADER + 4)), (status::SUCCESS, Some(data.len() as u32)));
    assert_eq!(std::fs::read_to_string(root.join("docs").join("ปี 2569").join("รายงาน.txt")).unwrap(), data);
    let mut rd = 49u16.to_le_bytes().to_vec();
    rd.extend_from_slice(&[0, 0]);
    rd.extend_from_slice(&100u32.to_le_bytes());
    rd.extend_from_slice(&6u64.to_le_bytes());
    let rd = fid_body(16, 48, &fid, &rd);
    let rr = ask(&mut c, cmd::READ, tid, &rd);
    assert_eq!(status_of(&rr), status::SUCCESS);
    assert_eq!(&rr[HEADER + 16..], &data.as_bytes()[6..106]);
    // past the end
    let mut past = rd.clone();
    past[8..16].copy_from_slice(&(data.len() as u64).to_le_bytes());
    assert_eq!(status_of(&ask(&mut c, cmd::READ, tid, &past)), status::END_OF_FILE);
    // its size, by QUERY_INFO FileStandardInformation
    let q = fid_body(24, 40, &fid, &[41, 0, 1, class::STANDARD, 0, 1, 0, 0]);
    let qr = ask(&mut c, cmd::QUERY_INFO, tid, &q);
    assert_eq!(status_of(&qr), status::SUCCESS);
    assert_eq!(u64_at(&qr, HEADER + 8 + 8), Some(data.len() as u64));
    // renamed, case not minded on the way: \ปี 2569\สรุป.txt
    let n = crate::share::utf16("ปี 2569\\สรุป.txt");
    let mut info = vec![0u8; 20];
    info[16..20].copy_from_slice(&(n.len() as u32).to_le_bytes());
    info.extend_from_slice(&n);
    let mut si = vec![33, 0, 1, class::RENAME];
    si.extend_from_slice(&(info.len() as u32).to_le_bytes());
    si.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
    let mut si = fid_body(16, 32, &fid, &si);
    si.extend_from_slice(&info);
    assert_eq!(status_of(&ask(&mut c, cmd::SET_INFO, tid, &si)), status::SUCCESS);
    assert!(root.join("docs").join("ปี 2569").join("สรุป.txt").exists());
    let close = fid_body(8, 24, &fid, &[24, 0, 1, 0]);
    let cl = ask(&mut c, cmd::CLOSE, tid, &close);
    assert_eq!((status_of(&cl), u64_at(&cl, HEADER + 48)), (status::SUCCESS, Some(data.len() as u64)), "its size after the close");
    assert_eq!(status_of(&ask(&mut c, cmd::CLOSE, tid, &close)), status::FILE_CLOSED);

    // the folder listed in pages of one entry: ., .., สรุป.txt, then no more
    let d = ask(&mut c, cmd::CREATE, tid, &create_req("ปี 2569", 0x0010_0081, 1, 0x1));
    let dfid = d[HEADER + 64..HEADER + 80].to_vec();
    let pat = crate::share::utf16("*");
    let mut qd = fid_body(8, 24, &dfid, &[33, 0, class::ID_BOTH_DIRECTORY, 0]);
    qd.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
    qd.extend_from_slice(&(pat.len() as u16).to_le_bytes());
    qd.extend_from_slice(&200u32.to_le_bytes());
    qd.extend_from_slice(&pat);
    let mut names = vec![];
    loop {
        let a = ask(&mut c, cmd::QUERY_DIRECTORY, tid, &qd);
        if status_of(&a) == status::NO_MORE_FILES {
            break;
        }
        assert_eq!(status_of(&a), status::SUCCESS);
        let e = &a[HEADER + 8..];
        let len = u32_at(e, 60).unwrap() as usize;
        names.push(crate::share::utf16_text(&e[104..104 + len]).unwrap());
        assert!(names.len() < 10);
    }
    assert_eq!(names, vec![".", "..", "สรุป.txt"]);
    // a pattern that matches nothing: NO_SUCH_FILE (restart)
    let mut none = qd.clone();
    none[3] = 1;
    let pat2 = crate::share::utf16("*.docx");
    none.truncate(32);
    none[26..28].copy_from_slice(&(pat2.len() as u16).to_le_bytes());
    none.extend_from_slice(&pat2);
    assert_eq!(status_of(&ask(&mut c, cmd::QUERY_DIRECTORY, tid, &none)), 0xc000_000f);
    ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &dfid, &[24, 0, 0, 0]));

    // deleted at its close; a folder not empty refuses to be deleted
    let f2 = ask(&mut c, cmd::CREATE, tid, &create_req("ปี 2569\\สรุป.txt", 0x0001_0080, 1, 0x1000));
    assert_eq!(status_of(&f2), status::SUCCESS);
    let nd = ask(&mut c, cmd::CREATE, tid, &create_req("ปี 2569", 0x0001_0080, 1, 0x1));
    let ndf = nd[HEADER + 64..HEADER + 80].to_vec();
    let mut disp = vec![33, 0, 1, class::DISPOSITION, 1, 0, 0, 0];
    disp.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
    let mut disp = fid_body(16, 32, &ndf, &disp);
    disp.push(1);
    assert_eq!(status_of(&ask(&mut c, cmd::SET_INFO, tid, &disp)), status::DIRECTORY_NOT_EMPTY);
    ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &f2[HEADER + 64..HEADER + 80], &[24, 0, 0, 0]));
    assert!(!root.join("docs").join("ปี 2569").join("สรุป.txt").exists(), "deleted at close");
    assert_eq!(status_of(&ask(&mut c, cmd::SET_INFO, tid, &disp)), status::SUCCESS, "empty now");
    ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &ndf, &[24, 0, 0, 0]));
    assert!(!root.join("docs").join("ปี 2569").exists());

    // the read share: read yes, anything that changes no
    let rf = ask(&mut c, cmd::CREATE, ro, &create_req("ราคา.TXT", 0x0012_0089, 1, 0x40));
    assert_eq!(status_of(&rf), status::SUCCESS, "found whatever the case");
    assert_eq!(status_of(&ask(&mut c, cmd::CREATE, ro, &create_req("ใหม่.txt", 0x0012_019f, 2, 0x40))), status::ACCESS_DENIED);
    assert_eq!(status_of(&ask(&mut c, cmd::CREATE, ro, &create_req("ราคา.txt", 0x0001_0080, 1, 0x1000))), status::ACCESS_DENIED);
    // names that would leave the share
    for bad in ["..\\docs\\x", "a:b", "x\\..\\..\\etc"] {
        let a = ask(&mut c, cmd::CREATE, tid, &create_req(bad, 0x0012_0089, 1, 0));
        assert!(matches!(status_of(&a), status::OBJECT_NAME_INVALID | status::OBJECT_PATH_NOT_FOUND), "{bad}");
    }
    // the file systems' size
    let rq = ask(&mut c, cmd::CREATE, tid, &create_req("", 0x0012_0089, 1, 0x1));
    let rfid = rq[HEADER + 64..HEADER + 80].to_vec();
    let fs = ask(&mut c, cmd::QUERY_INFO, tid, &fid_body(24, 40, &rfid, &[41, 0, 2, 7, 64, 0, 0, 0]));
    assert_eq!((status_of(&fs), u32_at(&fs, HEADER + 4)), (status::SUCCESS, Some(32)));
    // the share itself is never deleted
    assert_eq!(status_of(&ask(&mut c, cmd::CREATE, tid, &create_req("", 0x0001_0080, 1, 0x1001))), status::ACCESS_DENIED);

    // a compound: CREATE, QUERY_INFO and CLOSE of the same new file, related
    std::fs::write(root.join("docs").join("a.txt"), "abc").unwrap();
    let mut parts = vec![];
    for (i, (command, body)) in [(cmd::CREATE, create_req("A.TXT", 0x0012_0089, 1, 0)), (cmd::QUERY_INFO, fid_body(24, 40, &[0xff; 16], &[41, 0, 1, class::NETWORK_OPEN, 56, 0, 0, 0])), (cmd::CLOSE, fid_body(8, 24, &[0xff; 16], &[24, 0, 0, 0]))].into_iter().enumerate() {
        let mut h = Header { command, credits: 1, message_id: 100 + i as u64, session_id: if i == 0 { sid } else { u64::MAX }, tree_id: if i == 0 { tid } else { u32::MAX }, flags: flags::SIGNED | if i > 0 { flags::RELATED_OPERATIONS } else { 0 }, ..Header::default() };
        let mut m = wire::message(&h, &body);
        while i < 2 && m.len() % 8 != 0 {
            m.push(0);
        }
        if i < 2 {
            h.next_command = m.len() as u32;
            m[20..24].copy_from_slice(&h.next_command.to_le_bytes());
        }
        s.sign(&mut m);
        parts.push(m);
    }
    let all = send(&mut c, &parts.concat());
    let first = Header::parse(&all).unwrap();
    let second = &all[first.next_command as usize..];
    assert_eq!(status_of(second), status::SUCCESS, "QUERY_INFO of the file the CREATE opened");
    assert_eq!(u64_at(second, HEADER + 8 + 40), Some(3), "a.txt holds 3 bytes");
    let third = &second[Header::parse(second).unwrap().next_command as usize..];
    assert_eq!(status_of(third), status::SUCCESS);
    assert!(c.opens.len() <= 2, "the compound's file closed");

    // CANCEL has no answer; a tree let go takes its files; LOGOFF takes the rest
    assert_eq!(c.handle(&req(&s, cmd::CANCEL, sid, tid, 999, &[4, 0, 0, 0])), Out::Nothing);
    assert_eq!(status_of(&ask(&mut c, cmd::TREE_DISCONNECT, ro, &[4, 0, 0, 0])), status::SUCCESS);
    assert_eq!(status_of(&ask(&mut c, cmd::CREATE, ro, &create_req("ราคา.txt", 0x0012_0089, 1, 0))), status::NETWORK_NAME_DELETED);
    ask(&mut c, cmd::LOGOFF, 0, &[4, 0, 0, 0]);
    assert!(c.opens.is_empty() && c.trees.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn validate_negotiate_on_3_0() {
    let root = std::env::temp_dir().join(format!("phai-smb-v-{}", std::process::id()));
    std::fs::create_dir_all(root.join("docs")).unwrap();
    let mut c = file_server(&root);
    let (_, s, sid) = sign_in(&mut c, &[0x0202, 0x0300], "somchai", "ไผ่-2026");
    let ipc = Header::parse(&send(&mut c, &req(&s, cmd::TREE_CONNECT, sid, 0, 5, &tree_req("\\\\x\\IPC$")))).unwrap().tree_id;
    // what the client sent in negotiate_req: capabilities 0, its GUID 0x11.., security mode 1
    let mut input = 0u32.to_le_bytes().to_vec();
    input.extend_from_slice(&[0x11; 16]);
    input.extend_from_slice(&1u16.to_le_bytes());
    input.extend_from_slice(&2u16.to_le_bytes());
    input.extend_from_slice(&0x0202u16.to_le_bytes());
    input.extend_from_slice(&0x0300u16.to_le_bytes());
    let io = |input: &[u8]| {
        let mut b = 57u16.to_le_bytes().to_vec();
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&0x0014_0204u32.to_le_bytes());
        b.extend_from_slice(&[0xff; 16]);
        b.extend_from_slice(&((HEADER + 56) as u32).to_le_bytes());
        b.extend_from_slice(&(input.len() as u32).to_le_bytes());
        b.resize(56, 0);
        b.extend_from_slice(input);
        b
    };
    let a = send(&mut c, &req(&s, cmd::IOCTL, sid, ipc, 6, &io(&input)));
    assert_eq!(status_of(&a), status::SUCCESS);
    let out = &a[HEADER + 48..];
    assert_eq!((&out[4..20], u16_at(out, 20), u16_at(out, 22)), (&[0x22; 16][..], Some(3), Some(0x0300)));
    // changed on the way: the connection ends
    let mut bad = input.clone();
    bad[20] = 0;
    assert_eq!(c.handle(&req(&s, cmd::IOCTL, sid, ipc, 7, &io(&bad))), Out::Close);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn locks_hold_between_two_connections() {
    let root = std::env::temp_dir().join(format!("phai-smb-locks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::create_dir_all(root.join("sales")).unwrap();
    std::fs::write(root.join("docs").join("งบ.xlsx"), vec![7u8; 100]).unwrap();
    // one server (one lock table), two clients; the second names the file in other letters
    let cfg = file_server(&root).cfg.clone();
    let mut cs = Vec::new();
    let mut fids = Vec::new();
    for name in ["งบ.xlsx", "งบ.XLSX"] {
        let mut c = Connection::new(cfg.clone(), rng);
        let (r, s, sid) = sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026");
        assert_eq!(status_of(&r), status::SUCCESS);
        let t = send(&mut c, &req(&s, cmd::TREE_CONNECT, sid, 0, 20, &tree_req("\\\\phai-server\\docs")));
        let tid = Header::parse(&t).unwrap().tree_id;
        let cr = send(&mut c, &req(&s, cmd::CREATE, sid, tid, 21, &create_req(name, 0x0012_019f, 1, 0x40)));
        assert_eq!(status_of(&cr), status::SUCCESS);
        fids.push(cr[HEADER + 64..HEADER + 80].to_vec());
        cs.push((c, s, sid, tid));
    }
    let mut id = 30;
    let mut ask = |who: usize, command: u16, body: &[u8]| {
        id += 1;
        let (c, s, sid, tid) = &mut cs[who];
        status_of(&send(c, &req(s, command, *sid, *tid, id, body)))
    };
    let lock = |fid: &[u8], els: &[(u64, u64, u32)]| {
        let mut b = 48u16.to_le_bytes().to_vec();
        b.extend_from_slice(&(els.len() as u16).to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(fid);
        for (off, len, f) in els {
            b.extend_from_slice(&off.to_le_bytes());
            b.extend_from_slice(&len.to_le_bytes());
            b.extend_from_slice(&f.to_le_bytes());
            b.extend_from_slice(&[0; 4]);
        }
        b
    };
    let io = |fid: &[u8], write: bool, off: u64| {
        let mut b = 49u16.to_le_bytes().to_vec();
        b.extend_from_slice(&(if write { (HEADER + 48) as u16 } else { 0 }).to_le_bytes());
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&off.to_le_bytes());
        b.extend_from_slice(fid);
        b.resize(48, 0);
        if write {
            b.extend_from_slice(b"abcd");
        }
        b
    };
    let (a, b) = (&fids[0], &fids[1]);
    const SHARED: u32 = 0x1 | 0x10;
    const EXCL: u32 = 0x2 | 0x10;
    const UNLOCK: u32 = 0x4;
    // the first takes bytes 0-9 for itself
    assert_eq!(ask(0, cmd::LOCK, &lock(a, &[(0, 10, EXCL)])), status::SUCCESS);
    // the second may neither lock, read nor write there; past it, it may
    assert_eq!(ask(1, cmd::LOCK, &lock(b, &[(5, 10, SHARED)])), 0xc000_0055, "LOCK_NOT_GRANTED");
    assert_eq!(ask(1, cmd::LOCK, &lock(b, &[(5, 10, 0x1)])), 0xc000_0055, "a lock that would wait: refused at once");
    assert_eq!(ask(1, cmd::READ, &io(b, false, 8)), 0xc000_0054, "FILE_LOCK_CONFLICT");
    assert_eq!(ask(1, cmd::WRITE, &io(b, true, 0)), 0xc000_0054);
    assert_eq!(ask(1, cmd::READ, &io(b, false, 10)), status::SUCCESS);
    assert_eq!(ask(1, cmd::WRITE, &io(b, true, 50)), status::SUCCESS);
    // its own may
    assert_eq!(ask(0, cmd::WRITE, &io(a, true, 2)), status::SUCCESS);
    // a mixed request, and unlocking what was never locked, refused
    assert_eq!(ask(0, cmd::LOCK, &lock(a, &[(0, 10, UNLOCK), (20, 1, EXCL)])), status::INVALID_PARAMETER);
    assert_eq!(ask(0, cmd::LOCK, &lock(a, &[(0, 9, UNLOCK)])), 0xc000_007e, "RANGE_NOT_LOCKED");
    assert_eq!(ask(0, cmd::LOCK, &lock(a, &[(0, 10, UNLOCK)])), status::SUCCESS);
    assert_eq!(ask(1, cmd::LOCK, &lock(b, &[(5, 10, SHARED)])), status::SUCCESS);
    // shared: the other reads, cannot write; a close lets every range go
    assert_eq!(ask(0, cmd::READ, &io(a, false, 5)), status::SUCCESS);
    assert_eq!(ask(0, cmd::WRITE, &io(a, true, 5)), 0xc000_0054);
    assert_eq!(ask(1, cmd::CLOSE, &fid_body(8, 24, b, &[24, 0, 0, 0])), status::SUCCESS);
    assert_eq!(ask(0, cmd::WRITE, &io(a, true, 5)), status::SUCCESS);
    assert_eq!(ask(0, cmd::LOCK, &lock(a, &[(0, u64::MAX, EXCL)])), status::SUCCESS);
    // the connection gone: its ranges with it
    drop(ask);
    drop(cs.remove(0));
    assert_eq!(cfg.locks.files(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// CHANGE_NOTIFY's body (2.2.35): WATCH_TREE or not, the client's room, the folder, the filter.
fn notify_req(fid: &[u8], room: u32, filter: u32) -> Vec<u8> {
    let mut b = 32u16.to_le_bytes().to_vec();
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&room.to_le_bytes());
    b.extend_from_slice(fid);
    b.extend_from_slice(&filter.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b
}

#[test]
fn a_folder_watched_tells_its_changes() {
    use crate::watch::{action, filter, Change, Read};
    let root = std::env::temp_dir().join(format!("phai-smb-notify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs").join("ปี 2569")).unwrap();
    std::fs::write(root.join("docs").join("a.txt"), "x").unwrap();
    std::fs::create_dir_all(root.join("sales")).unwrap();
    let dir = root.join("docs").join("ปี 2569");
    let mut c = file_server(&root);
    let (_, s, sid) = sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026");
    let mut id = 10;
    let mut ask = |c: &mut Connection, command: u16, tid: u32, body: &[u8]| {
        id += 1;
        (send(c, &req(&s, command, sid, tid, id, body)), id)
    };
    let tid = Header::parse(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req(r"\\phai-server\docs")).0).unwrap().tree_id;
    let open = |c: &mut Connection, ask: &mut dyn FnMut(&mut Connection, u16, u32, &[u8]) -> (Vec<u8>, u64)| {
        let r = ask(c, cmd::CREATE, tid, &create_req("ปี 2569", 0x0012_0089, 1, 1)).0;
        assert_eq!(status_of(&r), status::SUCCESS);
        r[HEADER + 64..HEADER + 80].to_vec()
    };
    let fid = open(&mut c, &mut ask);
    let change = |name: &str, a: u32, f: u32| Change { dir: dir.clone(), name: name.into(), action: a, filter: f };

    // nothing changed yet: STATUS_PENDING, async, unsigned (3.3.4.1.1), credits granted
    let (r, mid) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, filter::FILE_NAME | filter::DIR_NAME));
    let h = Header::parse(&r).unwrap();
    assert_eq!((h.status, h.flags & flags::ASYNC_COMMAND != 0, h.message_id), (status::PENDING, true, mid));
    assert!(h.async_id != 0 && h.signature == [0; 16] && h.credits >= 1);
    assert!(c.outgoing().is_empty());

    // a file made there (and a write the filter does not ask about): the final answer, by its
    // async id, signed, no credits, one FILE_NOTIFY_INFORMATION
    c.take(Read { changes: vec![change("ใหม่.txt", action::ADDED, filter::FILE_NAME), change("a", action::MODIFIED, filter::SIZE)], overflow: false });
    c.fire();
    let out = c.outgoing();
    assert_eq!(out.len(), 1);
    let f = Header::parse(&out[0]).unwrap();
    assert_eq!((f.status, f.async_id, f.message_id, f.credits, f.command), (status::SUCCESS, h.async_id, mid, 0, cmd::CHANGE_NOTIFY));
    assert!(s.verify(&out[0]), "signed");
    let len = u32_at(&out[0], HEADER + 4).unwrap() as usize;
    assert_eq!(&out[0][HEADER + 2..HEADER + 4], &((HEADER + 8) as u16).to_le_bytes());
    assert_eq!(out[0][HEADER + 8..HEADER + 8 + len], crate::watch::entries(&[(action::ADDED, "ใหม่.txt".into())], 4096).unwrap()[..]);
    c.take(Read { changes: vec![change("ใหม่.txt", action::ADDED, filter::FILE_NAME)], overflow: false });
    c.fire();
    assert!(c.outgoing().is_empty(), "answered once: a change with no request waits");

    // the next request takes what waited, at once
    let (r, _) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, filter::FILE_NAME));
    assert_eq!(status_of(&r), status::SUCCESS);
    assert!(s.verify(&r));

    // CANCEL by message id: CANCELLED, by the same async id
    let (r, mid) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, filter::FILE_NAME));
    let aid = Header::parse(&r).unwrap().async_id;
    let cancel = wire::message(&Header { command: cmd::CANCEL, message_id: mid, session_id: sid, ..Header::default() }, &[4, 0, 0, 0]);
    assert!(send(&mut c, &cancel).is_empty(), "CANCEL has no answer of its own");
    let out = c.outgoing();
    assert_eq!(out.len(), 1);
    assert_eq!((Header::parse(&out[0]).unwrap().status, Header::parse(&out[0]).unwrap().async_id), (status::CANCELLED, aid));

    // more than the client's room, or more than are kept: NOTIFY_ENUM_DIR (read the folder again)
    let (_, _) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 16, filter::FILE_NAME));
    c.take(Read { changes: vec![change("ชื่อที่ยาวกว่าสิบหกไบต์.txt", action::ADDED, filter::FILE_NAME)], overflow: false });
    c.fire();
    assert_eq!(Header::parse(&c.outgoing()[0]).unwrap().status, 0x0000_010c);
    let many: Vec<Change> = (0..600).map(|i| change(&format!("{i}.txt"), action::ADDED, filter::FILE_NAME)).collect();
    c.take(Read { changes: many, overflow: false });
    let (r, _) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 65536, filter::FILE_NAME));
    assert_eq!(status_of(&r), 0x0000_010c, "600 kept as one 'read again'");
    let (_, _) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 65536, filter::FILE_NAME));
    c.take(Read { changes: vec![], overflow: true });
    c.fire();
    assert_eq!(Header::parse(&c.outgoing()[0]).unwrap().status, 0x0000_010c, "the kernel lost some");

    // the folder closed under a waiting request: NOTIFY_CLEANUP, then the CLOSE's own answer
    let (_, _) = ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, filter::FILE_NAME));
    let (r, _) = ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &fid, &[24, 0]));
    assert_eq!(status_of(&r), status::SUCCESS);
    assert_eq!(Header::parse(&c.outgoing()[0]).unwrap().status, 0x0000_010b);

    // a file is not watched; no filter is refused; a tree let go takes its waiting requests
    let file = ask(&mut c, cmd::CREATE, tid, &create_req("a.txt", 0x0012_0089, 1, 0x40)).0[HEADER + 64..HEADER + 80].to_vec();
    assert_eq!(status_of(&ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&file, 4096, filter::FILE_NAME)).0), status::INVALID_PARAMETER);
    let fid = open(&mut c, &mut ask);
    assert_eq!(status_of(&ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, 0)).0), status::INVALID_PARAMETER);
    assert_eq!(status_of(&ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&fid, 4096, filter::FILE_NAME)).0), status::PENDING);
    assert_eq!(status_of(&ask(&mut c, cmd::TREE_DISCONNECT, tid, &[4, 0, 0, 0]).0), status::SUCCESS);
    c.take(Read { changes: vec![change("b", action::ADDED, filter::FILE_NAME)], overflow: false });
    c.fire();
    assert!(c.outgoing().is_empty() && c.pending.is_empty(), "nothing left waiting");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tree_watched_tells_what_changes_below() {
    use crate::watch::{action, filter, Change, Read};
    let root = std::env::temp_dir().join(format!("phai-smb-tree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs").join("ปี 2569").join("ไตรมาส 1")).unwrap();
    std::fs::create_dir_all(root.join("sales")).unwrap();
    let docs = root.join("docs");
    let mut c = file_server(&root);
    let (_, s, sid) = sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026");
    let mut id = 10;
    let mut ask = |c: &mut Connection, command: u16, tid: u32, body: &[u8]| {
        id += 1;
        send(c, &req(&s, command, sid, tid, id, body))
    };
    let tid = Header::parse(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req(r"\phai-server\docs"))).unwrap().tree_id;
    let r = ask(&mut c, cmd::CREATE, tid, &create_req("", 0x0012_0089, 1, 1));
    let fid = r[HEADER + 64..HEADER + 80].to_vec();
    let mut tree = notify_req(&fid, 4096, filter::FILE_NAME | filter::DIR_NAME);
    tree[2] = 1; // WATCH_TREE
    assert_eq!(status_of(&ask(&mut c, cmd::CHANGE_NOTIFY, tid, &tree)), status::PENDING);
    assert_eq!(c.watcher.len(), 3, "the share's folder and the two under it");

    // a name two folders down: told as its path from the watched folder
    let q1 = docs.join("ปี 2569").join("ไตรมาส 1");
    c.take(Read { changes: vec![Change { dir: q1.clone(), name: "งบ.xlsx".into(), action: action::ADDED, filter: filter::FILE_NAME }], overflow: false });
    c.fire();
    let out = c.outgoing();
    let len = u32_at(&out[0], HEADER + 4).unwrap() as usize;
    assert_eq!(out[0][HEADER + 8..HEADER + 8 + len], crate::watch::entries(&[(action::ADDED, r"ปี 2569\ไตรมาส 1\งบ.xlsx".into())], 4096).unwrap()[..]);

    // a folder made below is watched too; one moved away is let go, with what is under it
    std::fs::create_dir_all(q1.join("ใหม่")).unwrap();
    c.take(Read { changes: vec![Change { dir: q1.clone(), name: "ใหม่".into(), action: action::ADDED, filter: filter::DIR_NAME }], overflow: false });
    assert_eq!(c.watcher.len(), 4);
    c.take(Read { changes: vec![Change { dir: docs.clone(), name: "ปี 2569".into(), action: action::RENAMED_OLD_NAME, filter: filter::DIR_NAME }], overflow: false });
    assert_eq!(c.watcher.len(), 1, "only the share's folder left");
    std::fs::rename(docs.join("ปี 2569"), docs.join("ปี 2570")).unwrap();
    c.take(Read { changes: vec![Change { dir: docs.clone(), name: "ปี 2570".into(), action: action::RENAMED_NEW_NAME, filter: filter::DIR_NAME }], overflow: false });
    assert_eq!(c.watcher.len(), 4, "the new name and all under it");

    // a folder not asked for as a tree: what is below is not its business
    let r = ask(&mut c, cmd::CREATE, tid, &create_req("ปี 2570", 0x0012_0089, 1, 1));
    let sub = r[HEADER + 64..HEADER + 80].to_vec();
    assert_eq!(status_of(&ask(&mut c, cmd::CHANGE_NOTIFY, tid, &notify_req(&sub, 4096, filter::FILE_NAME))), status::PENDING);
    let q1 = docs.join("ปี 2570").join("ไตรมาส 1");
    c.take(Read { changes: vec![Change { dir: q1, name: "x.txt".into(), action: action::ADDED, filter: filter::FILE_NAME }], overflow: false });
    c.fire();
    assert!(c.outgoing().is_empty(), "below it: not told to the folder that did not ask for its tree");
    c.take(Read { changes: vec![Change { dir: docs.join("ปี 2570"), name: "y.txt".into(), action: action::ADDED, filter: filter::FILE_NAME }], overflow: false });
    c.fire();
    assert_eq!(Header::parse(&c.outgoing()[0]).unwrap().status, status::SUCCESS, "in it: told");

    // closed: every watch it took let go
    assert_eq!(status_of(&ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &sub, &[24, 0]))), status::SUCCESS);
    assert_eq!(status_of(&ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &fid, &[24, 0]))), status::SUCCESS);
    assert!(c.watcher.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------- ส4: the share list

/// Through a whole signed session: IPC$, the `srvsvc` pipe, a bind written and read, the share
/// list by FSCTL_PIPE_TRANSCEIVE (a short buffer: the rest by READ); the person sees only the
/// shares they may open, and IPC$.
#[test]
fn the_share_list_comes_through_ipc() {
    let mut users = HashMap::new();
    users.insert("somchai".to_string(), nt_hash("ไผ่-2026"));
    let share = |n: &str, r: &str| crate::share::ShareDef { name: n.into(), dir: std::env::temp_dir(), remark: r.into() };
    let shares = vec![share("Docs", "เอกสาร"), share("hr", "บุคคล"), share("sales", "ฝ่ายขาย")];
    let access = Box::new(|u: &str, s: &str| match (u, s) {
        ("somchai", "Docs") => crate::share::Access::Write,
        ("somchai", "sales") => crate::share::Access::Read,
        _ => crate::share::Access::None,
    });
    let mut c = Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users, shares, access, ids: Box::new(|_| Some((20001, 19999, vec![19999]))), locks: Default::default(), tries: Default::default(), encrypt: false }), rng);
    let (_, s, sid) = sign_in(&mut c, &[0x0300, 0x0311], "somchai", "ไผ่-2026");
    let mut id = 10;
    let mut ask = |c: &mut Connection, command: u16, tid: u32, body: &[u8]| {
        id += 1;
        let a = send(c, &req(&s, command, sid, tid, id, body));
        assert!(s.verify(&a), "every answer signed");
        a
    };
    let ipc = Header::parse(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req(r"\\phai-server\IPC$"))).unwrap().tree_id;
    assert_eq!(status_of(&ask(&mut c, cmd::CREATE, ipc, &create_req("lsarpc", 0x0012_019f, 1, 0))), status::OBJECT_NAME_NOT_FOUND, "only srvsvc");
    let cr = ask(&mut c, cmd::CREATE, ipc, &create_req("srvsvc", 0x0012_019f, 1, 0));
    assert_eq!(status_of(&cr), status::SUCCESS);
    let fid = cr[HEADER + 64..HEADER + 80].to_vec();

    // bind: srvsvc 3.0 over NDR 2.0 (the UUIDs as carried: their first three fields little-endian)
    let srvsvc = [0xc8, 0x4f, 0x32, 0x4b, 0x70, 0x16, 0xd3, 0x01, 0x12, 0x78, 0x5a, 0x47, 0xbf, 0x6e, 0xe1, 0x88];
    let ndr = [0x04, 0x5d, 0x88, 0x8a, 0xeb, 0x1c, 0xc9, 0x11, 0x9f, 0xe8, 0x08, 0x00, 0x2b, 0x10, 0x48, 0x60];
    let pdu = |kind: u8, call: u32, body: &[u8]| {
        let mut p = vec![5, 0, kind, 3, 0x10, 0, 0, 0];
        p.extend_from_slice(&((16 + body.len()) as u16).to_le_bytes());
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&call.to_le_bytes());
        p.extend_from_slice(body);
        p
    };
    let mut b = vec![0xb8, 0x10, 0xb8, 0x10, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0];
    b.extend_from_slice(&srvsvc);
    b.extend_from_slice(&[3, 0, 0, 0]);
    b.extend_from_slice(&ndr);
    b.extend_from_slice(&[2, 0, 0, 0]);
    let bind = pdu(11, 1, &b);
    let mut w = 49u16.to_le_bytes().to_vec();
    w.extend_from_slice(&((HEADER + 48) as u16).to_le_bytes());
    w.extend_from_slice(&(bind.len() as u32).to_le_bytes());
    w.extend_from_slice(&[0; 8]);
    w.extend_from_slice(&fid);
    w.resize(48, 0);
    w.extend_from_slice(&bind);
    let wr = ask(&mut c, cmd::WRITE, ipc, &w);
    assert_eq!((status_of(&wr), u32_at(&wr, HEADER + 4)), (status::SUCCESS, Some(bind.len() as u32)));
    let read = |len: u32| {
        let mut r = 49u16.to_le_bytes().to_vec();
        r.extend_from_slice(&[0, 0]);
        r.extend_from_slice(&len.to_le_bytes());
        r.extend_from_slice(&[0; 8]);
        r.extend_from_slice(&fid);
        r.resize(49, 0);
        r
    };
    let ack = ask(&mut c, cmd::READ, ipc, &read(4280));
    assert_eq!(status_of(&ack), status::SUCCESS);
    let a = &ack[HEADER + 16..];
    assert_eq!((a[2], &a[26..38], a[38]), (12, &br"\PIPE\srvsvc"[..], 0), "bind_ack");
    assert_eq!(u16::from_le_bytes([a[44], a[45]]), 0, "accepted");
    assert_eq!(status_of(&ask(&mut c, cmd::READ, ipc, &read(4280))), 0xc000_00d9, "nothing more: the pipe is empty");

    // NetrShareEnum, level 1: ServerName null, the level twice, an empty container, no limit, no resume
    let mut stub = Vec::new();
    for v in [0u32, 1, 1, 0x2_0000, 0, 0, u32::MAX, 0] {
        stub.extend_from_slice(&v.to_le_bytes());
    }
    let mut rq = (stub.len() as u32).to_le_bytes().to_vec();
    rq.extend_from_slice(&[0, 0, 15, 0]);
    rq.extend_from_slice(&stub);
    let call = pdu(0, 2, &rq);
    let io = |max: u32| {
        let mut b = 57u16.to_le_bytes().to_vec();
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&0x0011_c017u32.to_le_bytes());
        b.extend_from_slice(&fid);
        b.extend_from_slice(&((HEADER + 56) as u32).to_le_bytes());
        b.extend_from_slice(&(call.len() as u32).to_le_bytes());
        b.extend_from_slice(&[0; 12]);
        b.extend_from_slice(&max.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.resize(56, 0);
        b.extend_from_slice(&call);
        b
    };
    let t = ask(&mut c, cmd::IOCTL, ipc, &io(4280));
    assert_eq!(status_of(&t), status::SUCCESS);
    let out = &t[HEADER + 48..];
    assert_eq!(u32_at(&t, HEADER + 36).unwrap() as usize, out.len());
    assert_eq!((out[2], out[3]), (2, 3), "one response, whole");
    assert_eq!(u32_at(out, 24 + 12), Some(3), "Docs, sales and IPC$");
    let text = String::from_utf16_lossy(&out.chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>());
    assert!(text.contains("Docs\0") && text.contains("sales\0") && text.contains("IPC$\0") && text.contains("ฝ่ายขาย\0"), "{text:?}");
    assert!(!text.contains("hr\0") && !text.contains("บุคคล"), "hr is not somchai's");
    // a buffer too short: what fits, BUFFER_OVERFLOW, the rest by READ
    let t = ask(&mut c, cmd::IOCTL, ipc, &io(40));
    assert_eq!((status_of(&t), t.len() - HEADER - 48), (status::BUFFER_OVERFLOW, 40));
    let rest = ask(&mut c, cmd::READ, ipc, &read(4280));
    assert_eq!(status_of(&rest), status::SUCCESS);
    assert_eq!([&t[HEADER + 48..], &rest[HEADER + 16..]].concat(), out, "the same answer, in two pieces");

    // closed: gone
    let mut cl = 24u16.to_le_bytes().to_vec();
    cl.extend_from_slice(&[0; 6]);
    cl.extend_from_slice(&fid);
    assert_eq!(status_of(&ask(&mut c, cmd::CLOSE, ipc, &cl)), status::SUCCESS);
    assert_eq!(status_of(&ask(&mut c, cmd::READ, ipc, &read(10))), status::FILE_CLOSED);
}

/// A folder swapped for a link out of the share while a file in it is open (the race between
/// looking a name up and using it, the audit of 2026-12-10): every later use of the open goes
/// through phai-beneath, so the kernel refuses the link; nothing outside is read, told or deleted.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_swapped_for_a_link_leads_nowhere() {
    let root = std::env::temp_dir().join(format!("phai-smb-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs").join("งาน")).unwrap();
    std::fs::create_dir_all(root.join("sales")).unwrap();
    std::fs::create_dir_all(root.join("outside")).unwrap();
    std::fs::write(root.join("docs").join("งาน").join("a.txt"), "ใน").unwrap();
    std::fs::write(root.join("outside").join("a.txt"), "นอก").unwrap();
    // the outside folder is the person's too: only the share's walls keep them out of it
    let mut c = file_server(&root);
    let (r, s, sid) = sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026");
    assert_eq!(status_of(&r), status::SUCCESS);
    let mut id = 10;
    let mut ask = |c: &mut Connection, command: u16, tid: u32, body: &[u8]| {
        id += 1;
        send(c, &req(&s, command, sid, tid, id, body))
    };
    let tid = Header::parse(&ask(&mut c, cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\docs"))).unwrap().tree_id;
    // a.txt opened to read and to be deleted when it closes
    let cr = ask(&mut c, cmd::CREATE, tid, &create_req("งาน\\a.txt", 0x0013_0089, 1, 0x1040));
    assert_eq!(status_of(&cr), status::SUCCESS);
    let fid = cr[HEADER + 64..HEADER + 80].to_vec();

    // the folder swapped for a link to the folder outside
    std::fs::rename(root.join("docs").join("งาน"), root.join("docs").join("งาน-เดิม")).unwrap();
    std::os::unix::fs::symlink(root.join("outside"), root.join("docs").join("งาน")).unwrap();

    // its attributes: refused, never the outside file's
    let q = fid_body(24, 40, &fid, &[41, 0, 1, class::STANDARD, 0, 1, 0, 0]);
    assert_eq!(status_of(&ask(&mut c, cmd::QUERY_INFO, tid, &q)), status::ACCESS_DENIED);
    // renamed through the link: refused, nothing moved
    let n = crate::share::utf16("ย้าย.txt");
    let mut info = vec![0u8; 20];
    info[16..20].copy_from_slice(&(n.len() as u32).to_le_bytes());
    info.extend_from_slice(&n);
    let mut si = vec![33, 0, 1, class::RENAME];
    si.extend_from_slice(&(info.len() as u32).to_le_bytes());
    si.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
    let mut si = fid_body(16, 32, &fid, &si);
    si.extend_from_slice(&info);
    assert_ne!(status_of(&ask(&mut c, cmd::SET_INFO, tid, &si)), status::SUCCESS);
    assert!(!root.join("docs").join("ย้าย.txt").exists());
    // closed: the delete asked at the open does not reach the file outside
    let cl = ask(&mut c, cmd::CLOSE, tid, &fid_body(8, 24, &fid, &[24, 0, 1, 0]));
    assert_eq!(status_of(&cl), status::SUCCESS);
    assert_eq!(std::fs::read_to_string(root.join("outside").join("a.txt")).unwrap(), "นอก");
    // and a new open through the link finds nothing
    assert_ne!(status_of(&ask(&mut c, cmd::CREATE, tid, &create_req("งาน\\a.txt", 0x0012_0089, 1, 0x40))), status::SUCCESS);
    let _ = std::fs::remove_dir_all(&root);
}

/// The one rule of names (docs/name-rules.md), and nothing a name holds breaks the log's line.
#[test]
fn a_name_is_read_by_the_one_rule() {
    for (given, is) in phai_sys::login::TRICKS {
        let mut c = server();
        Arc::get_mut(&mut c.cfg).unwrap().users.insert("kirati".into(), nt_hash("ไผ่-2026"));
        let (r2, _, sid) = sign_in(&mut c, &[0x0311], given, "ไผ่-2026");
        assert_eq!(status_of(&r2) == status::SUCCESS, is.is_some(), "{given:?}");
        assert_eq!(c.user_of(sid).as_deref(), *is, "{given:?}: the login is what they work as");
        assert!(c.events.iter().all(|e| !e.contains(char::is_control) && !e.contains('\u{200b}')), "{:?}", c.events);
    }
}

#[test]
fn guessing_is_held_across_connections() {
    let cfg = server().cfg;
    let from = |ip: &str, at: fn() -> u64| {
        let mut c = Connection::new(cfg.clone(), rng);
        (c.peer, c.clock) = (Some(ip.parse().unwrap()), at);
        c
    };
    for _ in 0..crate::tries::OF_A_NAME {
        let mut c = from("192.168.0.5", || 5);
        assert_eq!(status_of(&sign_in(&mut c, &[0x0311], "SomChai", "wrong").0), status::LOGON_FAILURE);
        assert!(c.slow);
    }
    // held: the right password too, from that address only, until the window is over
    let mut c = from("192.168.0.5", || 5);
    let (r, _, sid) = sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026");
    assert_eq!(status_of(&r), status::ACCOUNT_LOCKED_OUT);
    assert_eq!(status_of(&send(&mut c, &echo(sid, 3, None))), status::USER_SESSION_DELETED);
    assert!(c.slow && c.events.iter().any(|e| e.starts_with("sign-in held")));
    let mut c = from("192.168.0.6", || 5);
    assert_eq!(status_of(&sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026").0), status::SUCCESS);
    assert!(!c.slow);
    let mut c = from("192.168.0.5", || 5 + crate::tries::WINDOW);
    assert_eq!(status_of(&sign_in(&mut c, &[0x0311], "somchai", "ไผ่-2026").0), status::SUCCESS);
}
