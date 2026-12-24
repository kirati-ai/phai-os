//! The readers of phai-link, phai-ssh and phai-smb that take bytes from the network (the
//! security audit of 2026-12-10, item 15): frames, handshakes and messages, each driven the way
//! its server or client drives it.
//!
//! Where a reader sits behind a handshake, the seed is a whole conversation recorded between
//! Phai's own two sides with random numbers that start the same every time: replayed to one side,
//! it is still right, so the mutations reach past the handshake into what comes after it.

use phai_fuzz::Target;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

// ------------------------------------------------------------ random numbers that repeat

static SERVER_RNG: AtomicU64 = AtomicU64::new(1);
static DESK_RNG: AtomicU64 = AtomicU64::new(1);

fn splitmix(s: &AtomicU64, b: &mut [u8]) {
    for x in b {
        let mut z = s.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        *x = (z ^ (z >> 31)) as u8;
    }
}

fn server_rng(b: &mut [u8]) {
    splitmix(&SERVER_RNG, b)
}

fn desk_rng(b: &mut [u8]) {
    splitmix(&DESK_RNG, b)
}

fn rngs_again() {
    SERVER_RNG.store(1, Ordering::Relaxed);
    DESK_RNG.store(1, Ordering::Relaxed);
}

/// The PIN's four bytes, always the same (0x00010203: the PIN 066051).
fn pin_rng(b: &mut [u8]) {
    for (i, x) in b.iter_mut().enumerate() {
        *x = i as u8;
    }
}

// ------------------------------------------------------------ streams

/// One end of a connection in memory; what it writes is also kept.
struct End {
    rx: mpsc::Receiver<Vec<u8>>,
    tx: mpsc::Sender<Vec<u8>>,
    buf: Vec<u8>,
    at: usize,
    log: Arc<Mutex<Vec<u8>>>,
}

fn pair() -> (End, End, Arc<Mutex<Vec<u8>>>, Arc<Mutex<Vec<u8>>>) {
    let (ta, rb) = mpsc::channel();
    let (tb, ra) = mpsc::channel();
    let (la, lb) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    (End { rx: ra, tx: ta, buf: Vec::new(), at: 0, log: la.clone() }, End { rx: rb, tx: tb, buf: Vec::new(), at: 0, log: lb.clone() }, la, lb)
}

impl Read for End {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.at == self.buf.len() {
            match self.rx.recv() {
                Ok(b) => {
                    self.buf = b;
                    self.at = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Write for End {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.log.lock().unwrap().extend_from_slice(b);
        let _ = self.tx.send(b.to_vec());
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The other side, as the fuzzer's bytes: what is written goes nowhere.
struct Replay<'a>(&'a [u8]);

impl Read for Replay<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.read(out)
    }
}

impl Write for Replay<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ------------------------------------------------------------ phai-link

mod link {
    use super::*;
    use phai_link::files::{self, Attr, Op, Reply};
    use phai_link::noise::Keys;
    use phai_link::office::{self, Kept, Machines, Office};
    use std::net::{IpAddr, Ipv4Addr};

    pub const NOW: u64 = 1_765_000_000;
    pub const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    pub const PIN: &str = "066051";

    fn server_keys() -> Keys {
        Keys::from_private([2; 32])
    }

    fn desk_keys() -> Keys {
        Keys::from_private([1; 32])
    }

    pub fn kept() -> Kept {
        Kept { server_key: server_keys().public, server_name: "PHAI-SERVER".into(), my_name: "desk-1".into(), address: None }
    }

    /// The office as the fuzzer meets it: a PIN shown, and the Desktop already known (so meeting
    /// again goes as far as it can).
    pub fn office() -> Office {
        let mut m = Machines::default();
        m.add(desk_keys().public, "desk-1", NOW - 100);
        let o = Office::new("PHAI-SERVER", server_keys(), m);
        o.pins.lock().unwrap().make(NOW, pin_rng);
        o
    }

    /// The file requests a Desktop sends once in.
    pub fn ops() -> Vec<Op> {
        vec![
            Op::Stat { path: "เอกสาร/รายงาน.odt".into() },
            Op::List { path: "เอกสาร".into(), from: 0 },
            Op::Read { path: "เอกสาร/a.txt".into(), at: 0, len: 4096 },
            Op::Write { path: "เอกสาร/a.txt".into(), at: 5, data: b"hello".to_vec() },
            Op::Create { path: "เอกสาร/b".into(), mode: 0o644 },
            Op::Mkdir { path: "เอกสาร/c".into(), mode: 0o755 },
            Op::Unlink { path: "เอกสาร/b".into() },
            Op::Rmdir { path: "เอกสาร/c".into() },
            Op::Rename { from: "เอกสาร/a.txt".into(), to: "เอกสาร/b.txt".into() },
            Op::Truncate { path: "เอกสาร/b.txt".into(), size: 3 },
            Op::Touch { path: "เอกสาร/b.txt".into(), mtime: -1 },
        ]
    }

    pub fn replies() -> Vec<Reply> {
        let a = Attr { dir: false, size: 11, mtime: 1_765_000_000, mode: 0o644 };
        vec![
            Reply::Done,
            Reply::Attr(a),
            Reply::List { entries: vec![("a.txt".into(), a), ("ไผ่".into(), Attr { dir: true, ..a })], more: true },
            Reply::Data(b"hello".to_vec()),
            Reply::Wrote(5),
            Reply::Err(files::ENOENT),
        ]
    }

    /// Both sides' bytes of a join (or a meeting again) that went right, with a few file
    /// requests and answers after it: (what the Desktop sent, what the Server sent).
    pub fn conversation(joining: bool) -> (Vec<u8>, Vec<u8>) {
        rngs_again();
        let (s_end, d_end, s_log, d_log) = pair();
        let server = std::thread::spawn(move || {
            let o = office();
            if let Ok(mut peer) = o.serve(s_end, IP, NOW, server_rng) {
                for _ in 0..3 {
                    let Ok(m) = peer.link.recv() else { break };
                    let op = Op::decode(&m);
                    let r = match op {
                        Some(Op::Stat { .. }) => Reply::Attr(Attr { dir: true, size: 0, mtime: NOW as i64, mode: 0o755 }),
                        Some(Op::Read { .. }) => Reply::Data(b"hello".to_vec()),
                        _ => Reply::Err(files::EACCES),
                    };
                    let _ = peer.link.send(&r.encode());
                }
            }
        });
        let desk = std::thread::spawn(move || {
            let link = if joining { office::join(d_end, PIN, &desk_keys(), "desk-1", desk_rng).map(|(l, _)| l) } else { office::again(d_end, &desk_keys(), &kept(), desk_rng).map(|(l, _)| l) };
            if let Ok(mut l) = link {
                for op in [Op::Stat { path: "เอกสาร".into() }, Op::Read { path: "เอกสาร/a.txt".into(), at: 0, len: 5 }, Op::Unlink { path: "x/y".into() }] {
                    let _ = l.send(&op.encode());
                    let _ = l.recv();
                }
            }
        });
        let _ = (server.join(), desk.join());
        let d = d_log.lock().unwrap().clone();
        let s = s_log.lock().unwrap().clone();
        (d, s)
    }

    pub fn targets() -> Vec<Target> {
        vec![
            Target {
                name: "link-files",
                text: false,
                seeds: || ops().iter().map(Op::encode).chain(replies().iter().map(Reply::encode)).collect(),
                run: |b| {
                    if let Some(op) = Op::decode(b) {
                        assert_eq!(Op::decode(&op.encode()).as_ref(), Some(&op), "a request read back as written");
                    }
                    for op in ops() {
                        if let Some(r) = Reply::decode(&op, b) {
                            assert_eq!(Reply::decode(&op, &r.encode()).as_ref(), Some(&r), "an answer read back as written");
                        }
                    }
                    let _ = files::parts(&String::from_utf8_lossy(b));
                },
            },
            Target {
                name: "link-office",
                text: false,
                seeds: || vec![conversation(true).0, conversation(false).0],
                run: |b| {
                    // the Server's side: what a Desktop (or anyone on the network) sends it
                    rngs_again();
                    let o = office();
                    if let Ok(mut peer) = o.serve(Replay(b), IP, NOW, server_rng) {
                        for _ in 0..8 {
                            let Ok(m) = peer.link.recv() else { break };
                            let _ = Op::decode(&m);
                        }
                    }
                },
            },
            Target {
                name: "link-desk",
                text: false,
                seeds: || vec![conversation(true).1, conversation(false).1],
                run: |b| {
                    // the Desktop's side: what a Server (or someone pretending to be one) sends it
                    for joining in [true, false] {
                        rngs_again();
                        let link = if joining { office::join(Replay(b), PIN, &desk_keys(), "desk-1", desk_rng).map(|(l, _)| l) } else { office::again(Replay(b), &desk_keys(), &kept(), desk_rng).map(|(l, _)| l) };
                        if let Ok(mut l) = link {
                            for op in ops().iter().take(8) {
                                let Ok(m) = l.recv() else { break };
                                let _ = Reply::decode(op, &m);
                            }
                        }
                    }
                },
            },
            Target {
                name: "link-kept",
                text: true,
                seeds: || {
                    let mut m = Machines::default();
                    m.add([3; 32], "desk-1", NOW);
                    m.add([4; 32], "desk-1", NOW + 1);
                    vec![m.to_text().into_bytes(), Kept { address: Some("192.168.1.2:7447".into()), ..kept() }.to_text().into_bytes()]
                },
                run: |b| {
                    let s = String::from_utf8_lossy(b);
                    let (m, _) = Machines::parse(&s);
                    let (again, skipped) = Machines::parse(&m.to_text());
                    assert!(again.len() == m.len() && skipped == 0, "the machines' file read back as written");
                    if let Some(k) = Kept::parse(&s) {
                        let _ = Kept::parse(&k.to_text());
                    }
                },
            },
        ]
    }
}

// ------------------------------------------------------------ phai-ssh

mod ssh {
    use super::*;
    use phai_crypto::Sha256;
    use phai_ssh::auth;
    use phai_ssh::keys::{self, HostKey, UserKey};
    use phai_ssh::transport::{self, Cipher, Direction, KexInit};
    use phai_ssh::wire::{Reader, Writer};

    const H: [u8; 32] = [9; 32];
    const SID: [u8; 32] = [8; 32];

    /// The three ways a packet comes: before the first exchange, and under each cipher (fixed
    /// keys, as both ends would have them after an exchange).
    fn direction(kind: usize) -> Direction {
        match kind {
            0 => Direction::new(),
            1 => Direction::with(Cipher::new("chacha20-poly1305@openssh.com", &[5; 64], &[]), 3),
            2 => Direction::with(Cipher::new("aes256-gcm@openssh.com", &[6; 32], &[7; 12]), 3),
            _ => Direction::with(Cipher::new("aes128-gcm@openssh.com", &[6; 16], &[7; 12]), 3),
        }
    }

    /// Packets read one after another, as the server's and the client's read_packet do.
    fn packets(d: &mut Direction, mut b: &[u8]) {
        for _ in 0..64 {
            let Some(first) = b.get(..4) else { return };
            let first: [u8; 4] = first.try_into().unwrap();
            let Ok(n) = d.rest_len(&first) else { return };
            let Some(rest) = b.get(4..4 + n) else { return };
            if d.open(&first, rest).is_err() {
                return;
            }
            b = &b[4 + n..];
        }
    }

    fn ed25519_reply(k: &HostKey) -> Vec<u8> {
        let mut w = Writer::new(transport::MSG_KEX_ECDH_REPLY);
        w.string(&k.blob()).string(&[4; 32]).string(&k.sign(&H));
        w.0
    }

    fn ecdsa_reply() -> Vec<u8> {
        let private = [3u8; 32];
        let q = phai_crypto::p256::public_key(&private).map(|q| q.to_vec()).unwrap_or_default();
        let mut blob = Writer::default();
        blob.text("ecdsa-sha2-nistp256").text("nistp256").string(&q);
        let (r, s) = phai_crypto::p256::sign(&private, &Sha256::digest(&H)).unwrap_or_default();
        let mut inner = Writer::default();
        inner.mpint(&r).mpint(&s);
        let mut sig = Writer::default();
        sig.text("ecdsa-sha2-nistp256").string(&inner.0);
        let mut w = Writer::new(transport::MSG_KEX_ECDH_REPLY);
        w.string(&blob.0).string(&[4; 32]).string(&sig.0);
        w.0
    }

    fn rsa_blob(bits: usize) -> Vec<u8> {
        let mut n = vec![0u8; bits / 8 + 1];
        n[1] = 0x80;
        *n.last_mut().unwrap() = 0x2b;
        let mut w = Writer::default();
        w.text("ssh-rsa").string(&[1, 0, 1]).string(&n);
        w.0
    }

    fn rsa_reply(bits: usize, alg: &str) -> Vec<u8> {
        let mut sig = Writer::default();
        sig.text(alg).string(&vec![0x5a; bits / 8]);
        let mut w = Writer::new(transport::MSG_KEX_ECDH_REPLY);
        w.string(&rsa_blob(bits)).string(&[4; 32]).string(&sig.0);
        w.0
    }

    fn publickey_request(k: &HostKey, with_sig: bool) -> Vec<u8> {
        let blob = k.blob();
        let mut w = Writer::new(transport::MSG_USERAUTH_REQUEST);
        w.text("somchai").text("ssh-connection").text("publickey").boolean(with_sig).text("ssh-ed25519").string(&blob);
        if with_sig {
            w.string(&k.sign(&auth::signed_data(&SID, "somchai", "ssh-connection", "ssh-ed25519", &blob)));
        }
        w.0
    }

    pub fn targets() -> Vec<Target> {
        vec![
            Target {
                name: "ssh-packet",
                text: false,
                seeds: || {
                    (0..4)
                        .map(|kind| {
                            let mut d = direction(kind);
                            let mut out = Vec::new();
                            for p in [&KexInit::ours(&[1; 16], true)[..], &[transport::MSG_IGNORE, 0, 0, 0, 0], &[transport::MSG_NEWKEYS]] {
                                out.extend(d.seal(p, &[0x33; 64]));
                            }
                            out
                        })
                        .collect()
                },
                run: |b| {
                    for kind in 0..4 {
                        packets(&mut direction(kind), b);
                    }
                },
            },
            Target {
                name: "ssh-kex",
                text: false,
                seeds: || {
                    let mut ecdh_init = Writer::new(transport::MSG_KEX_ECDH_INIT);
                    ecdh_init.string(&[4; 32]);
                    vec![
                        KexInit::ours(&[1; 16], true),
                        transport::kexinit_payload(&[2; 16], &[transport::KEX[0], transport::KEX_STRICT_C], &transport::HOST_KEYS, &transport::CIPHERS),
                        ecdh_init.0,
                        ed25519_reply(&HostKey::from_seed([1; 32])),
                        ecdsa_reply(),
                        rsa_reply(2048, "rsa-sha2-256"),
                        rsa_reply(4096, "rsa-sha2-512"),
                    ]
                },
                run: |b| {
                    // KEXINIT, from either side
                    if let Some(k) = KexInit::parse(b) {
                        let _ = transport::agree(&k);
                        let _ = transport::agree_with(&k, &transport::CIPHERS);
                        let _ = transport::first_choice(&transport::KEX, &k.kex);
                        let _ = transport::first_choice(&transport::CIPHERS, &k.cipher_sc);
                    }
                    let body = b.get(1..).unwrap_or(&[]);
                    // KEX_ECDH_INIT, as the server reads it
                    if let Ok(q_c) = Reader::new(body).string() {
                        let _ = transport::ecdh(q_c, &[7; 32]);
                    }
                    // KEX_ECDH_REPLY, as the client reads it: K_S, Q_S, the signature
                    let mut r = Reader::new(body);
                    if let (Ok(k_s), Ok(_q_s), Ok(sig)) = (r.string(), r.string(), r.string()) {
                        for alg in ["ssh-ed25519", "rsa-sha2-256", "rsa-sha2-512", "ecdsa-sha2-nistp256"] {
                            let _ = keys::host_signature_ok(alg, k_s, &H, sig);
                        }
                        let _ = keys::fingerprint_of(k_s);
                    }
                },
            },
            Target {
                name: "ssh-auth",
                text: false,
                seeds: || {
                    let k = HostKey::from_seed([1; 32]);
                    let mut pw = Writer::new(transport::MSG_USERAUTH_REQUEST);
                    pw.text("somchai").text("ssh-connection").text("password").boolean(false).string("รหัสผ่าน".as_bytes());
                    let mut rsa = Writer::new(transport::MSG_USERAUTH_REQUEST);
                    let mut rsa_sig = Writer::default();
                    rsa_sig.text("rsa-sha2-256").string(&[0x5a; 255]);
                    rsa.text("somchai").text("ssh-connection").text("publickey").boolean(true).text("rsa-sha2-256").string(&rsa_blob(2048)).string(&rsa_sig.0);
                    let mut fail = Writer::new(transport::MSG_USERAUTH_FAILURE);
                    fail.name_list(&["publickey", "password", "keyboard-interactive"]).boolean(false);
                    let mut info = Writer::new(transport::MSG_USERAUTH_60);
                    info.text("").text("").text("").u32(2).text("Password: ").boolean(false).text("Again: ").boolean(false);
                    vec![publickey_request(&k, true), publickey_request(&k, false), pw.0, rsa.0, fail.0, info.0]
                },
                run: |b| {
                    let body = b.get(1..).unwrap_or(&[]);
                    // USERAUTH_REQUEST, as the server reads it
                    let mut r = Reader::new(body);
                    if let (Ok(name), Ok(service), Ok(method)) = (r.text(), r.text(), r.text()) {
                        match method.as_str() {
                            "publickey" => {
                                if let (Ok(_has_sig), Ok(alg), Ok(blob)) = (r.boolean(), r.text(), r.string()) {
                                    if let Some(key) = UserKey::from_blob(blob) {
                                        let sig = r.string().unwrap_or(&[]);
                                        let msg = auth::signed_data(&SID, &name, &service, &alg, blob);
                                        let _ = key.verify(&alg, &msg, sig);
                                        let _ = auth::for_log(&alg);
                                    }
                                }
                            }
                            "password" => {
                                let _ = (r.boolean(), r.string());
                            }
                            _ => {}
                        }
                        let _ = (auth::for_log(&name), auth::for_log(&method));
                    }
                    // USERAUTH_FAILURE and an INFO_REQUEST, as the client reads them
                    let _ = Reader::new(body).name_list();
                    let mut r = Reader::new(body);
                    let _ = (r.text(), r.text(), r.text());
                    let n = r.u32().unwrap_or(0).min(16);
                    for _ in 0..n {
                        let _ = (r.text(), r.boolean());
                    }
                    // a signature on its own, against a known key
                    let _ = UserKey::from_blob(&HostKey::from_seed([1; 32]).blob()).map(|k| k.verify("ssh-ed25519", &H, b));
                },
            },
            Target {
                name: "ssh-keyfile",
                text: true,
                seeds: || {
                    let k = HostKey::from_seed([1; 32]);
                    let line = format!("ssh-ed25519 {} somchai@phai\n", keys::base64_encode(&k.blob()));
                    vec![k.to_openssh("somchai@phai", 0x1234_5678).into_bytes(), line.into_bytes(), format!("ssh-rsa {} x\n", keys::base64_encode(&rsa_blob(2048))).into_bytes()]
                },
                run: |b| {
                    // the files a client or the server reads (authorized_keys, a key file)
                    let s = String::from_utf8_lossy(b);
                    let _ = keys::authorized_keys(&s);
                    let _ = HostKey::read_openssh(&s);
                    let _ = keys::base64_decode(&s);
                },
            },
        ]
    }
}

// ------------------------------------------------------------ phai-smb

mod smb {
    use super::*;
    use phai_crypto::md::hmac_md5;
    use phai_smb::conn::{Config, Connection, Out};
    use phai_smb::der::{self, put, Token};
    use phai_smb::negotiate::{self, cipher, ctx, dialect, sign, Offer, Preauth};
    use phai_smb::ntlm::{self, flag, gss_mic, nt_hash};
    use phai_smb::rpc::{self, Host, ShareEntry};
    use phai_smb::seal::{self, Sealer};
    use phai_smb::share::{Access, ShareDef};
    use phai_smb::sign::Signer;
    use phai_smb::wire::{self, cmd, flags, status, u16_at, u32_at, Header, HEADER};
    use phai_smb::wsd;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static SMB_RNG: AtomicU64 = AtomicU64::new(1);

    fn smb_rng(b: &mut [u8]) {
        splitmix(&SMB_RNG, b)
    }

    pub const PASSWORD: &str = "ไผ่-2026";
    const CFLAGS: u32 = flag::UNICODE | flag::NTLM | flag::KEY_EXCH | flag::N128 | flag::EXTENDED_SESSIONSECURITY | flag::SIGN | flag::VERSION;

    // phai-smb's own client of its tests (conn_tests.rs), lifted: NTLM's helpers it uses are the
    // crate's own (pub(crate)), so they are here as the specification says (MS-NLMP 3.3.2, RC4)
    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect()
    }

    fn ntowfv2(nt: &[u8; 16], user: &str, domain: &str) -> [u8; 16] {
        hmac_md5(nt, &[utf16(&user.to_uppercase()), utf16(domain)].concat())
    }

    fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, j as usize);
        }
        let (mut i, mut j) = (0u8, 0u8);
        data.iter()
            .map(|b| {
                i = i.wrapping_add(1);
                j = j.wrapping_add(s[i as usize]);
                s.swap(i as usize, j as usize);
                b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
            })
            .collect()
    }

    /// The share the fuzzer's person may read (never write): a folder in the temp folder, made
    /// once, the same for every block.
    pub fn root() -> &'static PathBuf {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let r = std::env::temp_dir().join("phai-fuzz-smb");
            let _ = std::fs::create_dir_all(r.join("docs").join("ปี 2569"));
            for (name, text) in [("a.txt", "abc"), ("ราคา.txt", "100 บาท"), ("ปี 2569/สรุป.txt", "สรุป")] {
                let p = r.join("docs").join(name);
                if !p.exists() {
                    let _ = std::fs::write(p, text);
                }
            }
            r
        })
    }

    /// What the share holds, two levels down: a share that may only be read must not change.
    pub fn listing() -> Vec<(String, u64)> {
        let mut out = Vec::new();
        let docs = root().join("docs");
        for d in [docs.clone(), docs.join("ปี 2569")] {
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    out.push((e.path().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0)));
                }
            }
        }
        out.sort();
        out
    }

    pub fn server() -> Connection {
        SMB_RNG.store(1, Ordering::Relaxed);
        let mut users = HashMap::new();
        users.insert("somchai".to_string(), nt_hash(PASSWORD));
        let shares = vec![ShareDef { name: "Docs".into(), dir: root().join("docs"), remark: "เอกสาร".into() }];
        let access = Box::new(|u: &str, s: &str| if u == "somchai" && s.eq_ignore_ascii_case("Docs") { Access::Read } else { Access::None });
        Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users, shares, access, ids: Box::new(|_| Some((20001, 19999, vec![19999]))), locks: Default::default(), tries: Default::default(), encrypt: false }), smb_rng)
    }

    fn send(c: &mut Connection, m: &[u8]) -> Option<Vec<u8>> {
        match c.handle(m) {
            Out::Send(r) => Some(r),
            Out::Nothing => Some(Vec::new()),
            Out::Close => None,
        }
    }

    pub fn negotiate_req(dialects: &[u16]) -> Vec<u8> {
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
            b[ctx_at + 4..ctx_at + 6].copy_from_slice(&3u16.to_le_bytes());
            let mut pre = vec![1u8, 0, 38, 0, 0, 0, 0, 0, 1, 0, 32, 0, 1, 0];
            pre.extend_from_slice(&[0x77; 32]);
            b.extend_from_slice(&pre);
            while (HEADER + b.len()) % 8 != 0 {
                b.push(0);
            }
            b.extend_from_slice(&[ctx::SIGNING as u8, 0, 6, 0, 0, 0, 0, 0, 2, 0, 2, 0, 1, 0]);
            while (HEADER + b.len()) % 8 != 0 {
                b.push(0);
            }
            b.extend_from_slice(&[ctx::ENCRYPTION as u8, 0, 6, 0, 0, 0, 0, 0, 2, 0, 2, 0, 1, 0]);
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

    fn sec_of(r: &[u8]) -> Option<Vec<u8>> {
        let off = u16_at(r, HEADER + 4)? as usize;
        let len = u16_at(r, HEADER + 6)? as usize;
        r.get(off..off + len).map(<[u8]>::to_vec)
    }

    /// The client's AUTHENTICATE answering `challenge`; and the key it chose.
    pub fn authenticate(neg: &[u8], challenge: &[u8], user: &str, password: &str) -> Option<(Vec<u8>, [u8; 16])> {
        let sc = challenge.get(24..32)?;
        let info_len = u16_at(challenge, 40)? as usize;
        let info_off = u32_at(challenge, 44)? as usize;
        let info = challenge.get(info_off..(info_off + info_len).checked_sub(4)?)?;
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
        Some((build(mic), key))
    }

    pub fn ntlm_negotiate() -> Vec<u8> {
        [&b"NTLMSSP\0\x01\0\0\0"[..], &CFLAGS.to_le_bytes(), &[0; 24]].concat()
    }

    pub fn mech_list() -> Vec<u8> {
        put(0x30, &put(0x06, der::OID_NTLMSSP))
    }

    pub fn spnego_init() -> Vec<u8> {
        put(0x60, &[put(0x06, der::OID_SPNEGO), put(0xa0, &put(0x30, &[put(0xa0, &mech_list()), put(0xa2, &put(0x04, &ntlm_negotiate()))].concat()))].concat())
    }

    /// Signs in as somchai on `dialects`: the client's signer, the session, and the requests sent.
    pub fn sign_in(c: &mut Connection, dialects: &[u16]) -> Option<(Signer, u64, Vec<Vec<u8>>)> {
        let nreq = negotiate_req(dialects);
        let nresp = send(c, &nreq)?;
        let d = u16_at(&nresp, HEADER + 4)?;
        let mut pre = Preauth::default();
        pre.add(&nreq);
        pre.add(&nresp);
        let neg = ntlm_negotiate();
        let r1q = setup_req(0, 1, &spnego_init());
        let r1 = send(c, &r1q)?;
        let sid = Header::parse(&r1)?.session_id;
        pre.add(&r1q);
        pre.add(&r1);
        let sec1 = sec_of(&r1)?;
        let Some(Token::Resp { token: Some(ch), .. }) = der::parse_client(&sec1) else { return None };
        let (auth, key) = authenticate(&neg, ch, "somchai", PASSWORD)?;
        let mic = gss_mic(&key, CFLAGS, false, 0, &mech_list());
        let resp = put(0xa1, &put(0x30, &[put(0xa2, &put(0x04, &auth)), put(0xa3, &put(0x04, &mic))].concat()));
        let r2q = setup_req(sid, 2, &resp);
        pre.add(&r2q);
        let r2 = send(c, &r2q)?;
        if Header::parse(&r2)?.status != status::SUCCESS {
            return None;
        }
        let alg = match d {
            dialect::SMB311 => sign::AES_GMAC,
            x if x >= dialect::SMB30 => sign::AES_CMAC,
            _ => sign::HMAC_SHA256,
        };
        Some((Signer::new(d, alg, &key, &pre.0), sid, vec![nreq, r1q, r2q]))
    }

    /// Each message of a compound given the session and signed, as a signed-in client sends
    /// it: what the fuzzer changed in a body then reaches the command's reader.
    pub fn sign_parts(m: &mut [u8], s: &Signer, sid: u64) {
        let mut at = 0;
        for _ in 0..64 {
            let Some(h) = Header::parse(&m[at..]) else { return };
            let end = if h.next_command == 0 { m.len() } else { at.saturating_add(h.next_command as usize) };
            if end <= at || end > m.len() {
                return;
            }
            if h.flags & flags::RELATED_OPERATIONS == 0 {
                m[at + 40..at + 48].copy_from_slice(&sid.to_le_bytes());
            }
            s.sign(&mut m[at..end]);
            if h.next_command == 0 {
                return;
            }
            at = end;
        }
    }

    /// The messages in `b`, framed as on TCP (2.1), at most 64.
    pub fn frames(mut b: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        while out.len() < 64 {
            let Some(head) = b.get(..4) else { break };
            let Ok(n) = wire::frame_len(head.try_into().unwrap()) else { break };
            let n = n.min(b.len() - 4);
            if n == 0 {
                break;
            }
            out.push(&b[4..4 + n]);
            b = &b[4 + n..];
        }
        out
    }

    pub const DIALECTS: [&[u16]; 3] = [&[0x0202, 0x0210, 0x0300, 0x0302, 0x0311], &[0x0300, 0x0302], &[0x0202, 0x0210]];

    // ---- the requests of a session (conn_tests.rs's, lifted)

    fn tree_req(path: &str) -> Vec<u8> {
        let p = utf16(path);
        let mut b = vec![9, 0, 0, 0];
        b.extend_from_slice(&((HEADER + 8) as u16).to_le_bytes());
        b.extend_from_slice(&(p.len() as u16).to_le_bytes());
        b.extend_from_slice(&p);
        b
    }

    fn create_req(name: &str, access: u32, disposition: u32, options: u32) -> Vec<u8> {
        let n = utf16(name);
        let mut b = 57u16.to_le_bytes().to_vec();
        b.extend_from_slice(&[0; 22]);
        b.extend_from_slice(&access.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&7u32.to_le_bytes());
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

    fn read_req(fid: &[u8], len: u32, offset: u64) -> Vec<u8> {
        let mut r = 49u16.to_le_bytes().to_vec();
        r.extend_from_slice(&[0, 0]);
        r.extend_from_slice(&len.to_le_bytes());
        r.extend_from_slice(&offset.to_le_bytes());
        r.extend_from_slice(fid);
        r.resize(49, 0);
        r
    }

    fn write_req(fid: &[u8], data: &[u8]) -> Vec<u8> {
        let mut w = 49u16.to_le_bytes().to_vec();
        w.extend_from_slice(&((HEADER + 48) as u16).to_le_bytes());
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&[0; 8]);
        w.extend_from_slice(fid);
        w.resize(48, 0);
        w.extend_from_slice(data);
        w
    }

    fn query_dir(fid: &[u8], pattern: &str, class: u8, restart: bool) -> Vec<u8> {
        let pat = utf16(pattern);
        let mut qd = fid_body(8, 24, fid, &[33, 0, class, restart as u8]);
        qd.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
        qd.extend_from_slice(&(pat.len() as u16).to_le_bytes());
        qd.extend_from_slice(&4096u32.to_le_bytes());
        qd.extend_from_slice(&pat);
        qd
    }

    fn pdu(kind: u8, call: u32, body: &[u8]) -> Vec<u8> {
        let mut p = vec![5, 0, kind, 3, 0x10, 0, 0, 0];
        p.extend_from_slice(&((16 + body.len()) as u16).to_le_bytes());
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&call.to_le_bytes());
        p.extend_from_slice(body);
        p
    }

    /// A bind to srvsvc 3.0 over NDR 2.0 (the UUIDs as carried).
    pub fn rpc_bind() -> Vec<u8> {
        let srvsvc = [0xc8, 0x4f, 0x32, 0x4b, 0x70, 0x16, 0xd3, 0x01, 0x12, 0x78, 0x5a, 0x47, 0xbf, 0x6e, 0xe1, 0x88];
        let ndr = [0x04, 0x5d, 0x88, 0x8a, 0xeb, 0x1c, 0xc9, 0x11, 0x9f, 0xe8, 0x08, 0x00, 0x2b, 0x10, 0x48, 0x60];
        let mut b = vec![0xb8, 0x10, 0xb8, 0x10, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0];
        b.extend_from_slice(&srvsvc);
        b.extend_from_slice(&[3, 0, 0, 0]);
        b.extend_from_slice(&ndr);
        b.extend_from_slice(&[2, 0, 0, 0]);
        pdu(11, 1, &b)
    }

    /// A request: NetrShareEnum (15) level 1, NetrShareGetInfo (16) or NetrServerGetInfo (21).
    pub fn rpc_request(call: u32, opnum: u16) -> Vec<u8> {
        let mut stub = Vec::new();
        let words: &[u32] = match opnum {
            15 => &[0, 1, 1, 0x2_0000, 0, 0, u32::MAX, 0],
            // ServerName null, the share's name as a conformant string ("Docs"), level 1
            16 => &[0, 5, 0, 5],
            _ => &[0, 101],
        };
        for v in words {
            stub.extend_from_slice(&v.to_le_bytes());
        }
        if opnum == 16 {
            stub.extend_from_slice(&utf16("Docs\0"));
            stub.extend_from_slice(&[0, 0]);
            stub.extend_from_slice(&1u32.to_le_bytes());
        }
        let mut rq = (stub.len() as u32).to_le_bytes().to_vec();
        rq.extend_from_slice(&[0, 0]);
        rq.extend_from_slice(&opnum.to_le_bytes());
        rq.extend_from_slice(&stub);
        pdu(0, call, &rq)
    }

    fn ioctl_req(fid: &[u8], code: u32, input: &[u8], max: u32) -> Vec<u8> {
        let mut b = 57u16.to_le_bytes().to_vec();
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&code.to_le_bytes());
        b.extend_from_slice(fid);
        b.extend_from_slice(&((HEADER + 56) as u32).to_le_bytes());
        b.extend_from_slice(&(input.len() as u32).to_le_bytes());
        b.extend_from_slice(&[0; 12]);
        b.extend_from_slice(&max.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.resize(56, 0);
        b.extend_from_slice(input);
        b
    }

    /// A session as a client goes through it, recorded as the fuzzer's input: the dialect's
    /// choice, then the requests (framed, unsigned: the harness signs them).
    struct Rec {
        c: Connection,
        s: Signer,
        sid: u64,
        id: u64,
        out: Vec<u8>,
    }

    impl Rec {
        fn new(choice: u8) -> Option<Rec> {
            let mut c = server();
            let (s, sid, _) = sign_in(&mut c, DIALECTS[choice as usize])?;
            Some(Rec { c, s, sid, id: 10, out: vec![choice] })
        }

        fn ask(&mut self, command: u16, tid: u32, body: &[u8]) -> Vec<u8> {
            self.id += 1;
            let m = wire::message(&Header { command, credits: 1, message_id: self.id, session_id: self.sid, tree_id: tid, ..Header::default() }, body);
            self.raw(m)
        }

        fn raw(&mut self, m: Vec<u8>) -> Vec<u8> {
            self.out.extend(wire::frame(&m));
            let mut sm = m;
            sign_parts(&mut sm, &self.s, self.sid);
            send(&mut self.c, &sm).unwrap_or_default()
        }

        fn fid(r: &[u8]) -> Vec<u8> {
            r.get(HEADER + 64..HEADER + 80).map(<[u8]>::to_vec).unwrap_or_else(|| vec![0xff; 16])
        }

        fn tid(r: &[u8]) -> u32 {
            Header::parse(r).map(|h| h.tree_id).unwrap_or(0)
        }
    }

    /// The files of the share: listed, read, asked about, watched, locked, refused when changed.
    fn files_seed(choice: u8) -> Option<Vec<u8>> {
        let mut r = Rec::new(choice)?;
        let tid = Rec::tid(&r.ask(cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\Docs")));
        let d = Rec::fid(&r.ask(cmd::CREATE, tid, &create_req("ปี 2569", 0x0010_0081, 1, 0x1)));
        r.ask(cmd::QUERY_DIRECTORY, tid, &query_dir(&d, "*", 37, true));
        r.ask(cmd::QUERY_DIRECTORY, tid, &query_dir(&d, "*.txt", 3, true));
        r.ask(cmd::CHANGE_NOTIFY, tid, &fid_body(8, 32, &d, &[32, 0, 1, 0, 0, 0x10, 0, 0]));
        r.ask(cmd::CLOSE, tid, &fid_body(8, 24, &d, &[24, 0, 0, 0]));
        let f = Rec::fid(&r.ask(cmd::CREATE, tid, &create_req("ราคา.TXT", 0x0012_0089, 1, 0x40)));
        r.ask(cmd::READ, tid, &read_req(&f, 100, 0));
        r.ask(cmd::QUERY_INFO, tid, &fid_body(24, 40, &f, &[41, 0, 1, 5, 24, 0, 0, 0]));
        r.ask(cmd::QUERY_INFO, tid, &fid_body(24, 40, &f, &[41, 0, 1, 34, 56, 0, 0, 0]));
        r.ask(cmd::QUERY_INFO, tid, &fid_body(24, 40, &f, &[41, 0, 2, 7, 64, 0, 0, 0]));
        r.ask(cmd::QUERY_INFO, tid, &fid_body(24, 40, &f, &[41, 0, 3, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0]));
        let mut lock = fid_body(8, 24, &f, &[48, 0, 1, 0, 0, 0, 0, 0]);
        lock.extend_from_slice(&0u64.to_le_bytes());
        lock.extend_from_slice(&3u64.to_le_bytes());
        lock.extend_from_slice(&0x12u32.to_le_bytes());
        lock.extend_from_slice(&0u32.to_le_bytes());
        r.ask(cmd::LOCK, tid, &lock);
        r.ask(cmd::FLUSH, tid, &fid_body(8, 24, &f, &[24, 0, 0, 0]));
        r.ask(cmd::WRITE, tid, &write_req(&f, "แก้".as_bytes()));
        let n = utf16("ใหม่.txt");
        let mut info = vec![0u8; 20];
        info[16..20].copy_from_slice(&(n.len() as u32).to_le_bytes());
        info.extend_from_slice(&n);
        let mut si = vec![33, 0, 1, 10];
        si.extend_from_slice(&(info.len() as u32).to_le_bytes());
        si.extend_from_slice(&((HEADER + 32) as u16).to_le_bytes());
        let mut si = fid_body(16, 32, &f, &si);
        si.extend_from_slice(&info);
        r.ask(cmd::SET_INFO, tid, &si);
        r.ask(cmd::CLOSE, tid, &fid_body(8, 24, &f, &[24, 0, 1, 0]));
        r.ask(cmd::CREATE, tid, &create_req("ใหม่.txt", 0x0012_019f, 2, 0x40));
        r.ask(cmd::CREATE, tid, &create_req("..\\x", 0x0012_0089, 1, 0));
        r.ask(cmd::ECHO, 0, &[4, 0, 0, 0]);
        r.ask(cmd::CANCEL, tid, &[4, 0, 0, 0]);
        r.ask(cmd::TREE_DISCONNECT, tid, &[4, 0, 0, 0]);
        r.ask(cmd::LOGOFF, 0, &[4, 0, 0, 0]);
        Some(r.out)
    }

    /// IPC$ and the srvsvc pipe: a bind written and read, the share list by a transceive.
    fn pipe_seed(choice: u8) -> Option<Vec<u8>> {
        let mut r = Rec::new(choice)?;
        let ipc = Rec::tid(&r.ask(cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\IPC$")));
        let f = Rec::fid(&r.ask(cmd::CREATE, ipc, &create_req("srvsvc", 0x0012_019f, 1, 0)));
        r.ask(cmd::WRITE, ipc, &write_req(&f, &rpc_bind()));
        r.ask(cmd::READ, ipc, &read_req(&f, 4280, 0));
        r.ask(cmd::IOCTL, ipc, &ioctl_req(&f, 0x0011_c017, &rpc_request(2, 15), 4280));
        r.ask(cmd::IOCTL, ipc, &ioctl_req(&f, 0x0011_c017, &rpc_request(3, 16), 40));
        r.ask(cmd::READ, ipc, &read_req(&f, 4280, 0));
        r.ask(cmd::IOCTL, ipc, &ioctl_req(&f, 0x0011_c017, &rpc_request(4, 21), 4280));
        // FSCTL_VALIDATE_NEGOTIATE_INFO: what the client sent in its NEGOTIATE
        let mut v = 0u32.to_le_bytes().to_vec();
        v.extend_from_slice(&[0x11; 16]);
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&0x0300u16.to_le_bytes());
        v.extend_from_slice(&0x0302u16.to_le_bytes());
        r.ask(cmd::IOCTL, ipc, &ioctl_req(&[0xff; 16], 0x0014_0204, &v, 24));
        r.ask(cmd::CLOSE, ipc, &fid_body(8, 24, &f, &[24, 0, 0, 0]));
        Some(r.out)
    }

    /// A compound: CREATE, QUERY_INFO and CLOSE of one file, related.
    fn compound_seed(choice: u8) -> Option<Vec<u8>> {
        let mut r = Rec::new(choice)?;
        let tid = Rec::tid(&r.ask(cmd::TREE_CONNECT, 0, &tree_req("\\\\phai-server\\docs")));
        let mut parts = vec![];
        for (i, (command, body)) in [(cmd::CREATE, create_req("A.TXT", 0x0012_0089, 1, 0)), (cmd::QUERY_INFO, fid_body(24, 40, &[0xff; 16], &[41, 0, 1, 34, 56, 0, 0, 0])), (cmd::CLOSE, fid_body(8, 24, &[0xff; 16], &[24, 0, 0, 0]))].into_iter().enumerate() {
            let mut h = Header { command, credits: 1, message_id: 100 + i as u64, session_id: if i == 0 { r.sid } else { u64::MAX }, tree_id: if i == 0 { tid } else { u32::MAX }, flags: if i > 0 { flags::RELATED_OPERATIONS } else { 0 }, ..Header::default() };
            let mut m = wire::message(&h, &body);
            while i < 2 && m.len() % 8 != 0 {
                m.push(0);
            }
            if i < 2 {
                h.next_command = m.len() as u32;
                m[20..24].copy_from_slice(&h.next_command.to_le_bytes());
            }
            parts.push(m);
        }
        r.raw(parts.concat());
        Some(r.out)
    }

    fn smb1_negotiate() -> Vec<u8> {
        let mut m = wire::PROTOCOL1.to_vec();
        m.push(0x72);
        m.extend_from_slice(&[0; 27]);
        m.push(0);
        let bytes: Vec<u8> = ["NT LM 0.12", "SMB 2.002", "SMB 2.???"].iter().flat_map(|n| [&[2u8][..], n.as_bytes(), &[0]].concat()).collect();
        m.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        m.extend_from_slice(&bytes);
        m
    }

    fn me() -> wsd::Device {
        wsd::Device { address: wsd::urn(&[0x22; 16]), name: "phai-server".into(), workgroup: "WORKGROUP".into(), version: "0.1.0".into(), instance: 1_796_000_000 }
    }

    fn host() -> Host {
        Host { name: "phai-server".into(), comment: "Phai Server".into(), shares: vec![ShareEntry { name: "Docs".into(), kind: rpc::STYPE_DISKTREE, remark: "เอกสาร".into() }] }
    }

    pub fn targets() -> Vec<Target> {
        vec![
            Target {
                name: "smb-wire",
                text: false,
                seeds: || {
                    let mut c = server();
                    let sent = sign_in(&mut c, DIALECTS[0]).map(|s| s.2).unwrap_or_default();
                    let auth = authenticate(&ntlm_negotiate(), &ntlm::challenge(ntlm::challenge_flags(CFLAGS), [1; 8], "phai-server", 0), "somchai", PASSWORD).map(|a| a.0).unwrap_or_default();
                    let server_seal = Sealer::new(dialect::SMB311, cipher::AES128_GCM, &[5; 16], &[6; 64], [1, 2, 3, 4]);
                    let sealed = server_seal.client_side().seal(&negotiate_req(&[0x0311]), 7);
                    let ccm = Sealer::new(dialect::SMB30, cipher::AES128_CCM, &[5; 16], &[6; 64], [1, 2, 3, 4]).client_side().seal(b"0123456789", 9);
                    let mut v = sent;
                    v.extend([smb1_negotiate(), spnego_init(), ntlm_negotiate(), auth, sealed, ccm]);
                    v
                },
                run: |b| {
                    let _ = Header::parse(b);
                    if let Some(head) = b.get(..4) {
                        let _ = wire::frame_len(head.try_into().unwrap());
                    }
                    if let Ok(req) = negotiate::parse(b) {
                        let _ = negotiate::answer(&req, &Offer { guid: [0x22; 16], now: 0, salt: [3; 32] });
                    }
                    let _ = negotiate::smb1(b);
                    let mut p = Preauth::default();
                    p.add(b);
                    // SPNEGO and NTLM, as a SESSION_SETUP's security buffer brings them
                    let _ = ntlm::read_negotiate(b);
                    if let Some(a) = ntlm::read_authenticate(b) {
                        let _ = ntlm::check(&a, b, &nt_hash(PASSWORD), &[1; 8], &ntlm_negotiate(), &[]);
                    }
                    if let Some(t) = der::parse_client(b) {
                        if let Token::Init { token: Some(n), .. } | Token::Resp { token: Some(n), .. } = t {
                            let _ = (ntlm::read_negotiate(n), ntlm::read_authenticate(n));
                        }
                    }
                    let mut rest = b;
                    for _ in 0..64 {
                        let Some((_, inner, after)) = der::tlv(rest) else { break };
                        let _ = der::tlv(inner);
                        rest = after;
                    }
                    // a sealed message (3.1.4.3): its session, then opened
                    let _ = seal::session_of(b);
                    for (d, c) in [(dialect::SMB311, cipher::AES128_GCM), (dialect::SMB311, cipher::AES256_GCM), (dialect::SMB311, cipher::AES256_CCM), (dialect::SMB30, cipher::AES128_CCM)] {
                        let _ = Sealer::new(d, c, &[5; 16], &[6; 64], [1, 2, 3, 4]).open(b);
                    }
                },
            },
            Target {
                name: "smb-signin",
                text: false,
                seeds: || {
                    let mut v: Vec<Vec<u8>> = DIALECTS
                        .iter()
                        .filter_map(|d| {
                            let mut c = server();
                            sign_in(&mut c, d).map(|(_, _, sent)| sent.iter().flat_map(|m| wire::frame(m)).collect())
                        })
                        .collect();
                    v.push([wire::frame(&smb1_negotiate()), wire::frame(&negotiate_req(&[0x02ff, 0x0311]))].concat());
                    v
                },
                run: |b| {
                    // whoever reaches port 445 before signing in: NEGOTIATE, SMB1's, SESSION_SETUP
                    let mut c = server();
                    for m in frames(b) {
                        if c.handle(m) == Out::Close {
                            break;
                        }
                    }
                },
            },
            Target {
                name: "smb-session",
                text: false,
                seeds: || (0..3u8).flat_map(|d| [files_seed(d), pipe_seed(d), compound_seed(d)]).flatten().collect(),
                run: |b| {
                    // a person signed in: each request given the session and signed, so what
                    // changed reaches the commands (the shares read-only: nothing may change)
                    let before = listing();
                    let mut c = server();
                    let choice = b.first().map_or(0, |x| (x % 3) as usize);
                    let (s, sid, _) = sign_in(&mut c, DIALECTS[choice]).expect("the harness signs in");
                    for m in frames(b.get(1..).unwrap_or(&[])) {
                        let mut m = m.to_vec();
                        sign_parts(&mut m, &s, sid);
                        if c.handle(&m) == Out::Close {
                            break;
                        }
                        c.changes();
                        let _ = c.outgoing();
                    }
                    drop(c);
                    assert_eq!(listing(), before, "a share that may only be read was changed");
                },
            },
            Target {
                name: "smb-rpc",
                text: false,
                seeds: || vec![[rpc_bind(), rpc_request(2, 15), rpc_request(3, 16), rpc_request(4, 21)].concat()],
                run: |b| {
                    // srvsvc's PDUs, written whole, then in pieces of a few bytes
                    for piece in [b.len().max(1), 7] {
                        let mut p = rpc::Pipe::new();
                        for chunk in b.chunks(piece) {
                            if p.write(chunk, &host()).is_err() {
                                break;
                            }
                            while p.read(4280).is_some() {}
                        }
                    }
                },
            },
            Target {
                name: "smb-wsd",
                text: true,
                seeds: || {
                    let env = |action: &str, body: &str| format!(r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof"><soap:Header><wsa:To>{}</wsa:To><wsa:Action>{action}</wsa:Action><wsa:MessageID>urn:uuid:0a6dc791-2be6-4991-9af1-454778a1917a</wsa:MessageID></soap:Header><soap:Body>{body}</soap:Body></soap:Envelope>"#, me().address);
                    vec![
                        env("http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe", "<wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe>").into_bytes(),
                        env("http://schemas.xmlsoap.org/ws/2005/04/discovery/Resolve", &format!("<wsd:Resolve><wsa:EndpointReference><wsa:Address>{}</wsa:Address></wsa:EndpointReference></wsd:Resolve>", me().address)).into_bytes(),
                        env("http://schemas.xmlsoap.org/ws/2004/09/transfer/Get", "").replace("&#x30;", "&amp;&lt;&#x30;").into_bytes(),
                    ]
                },
                run: |b| {
                    // WS-Discovery's datagrams from the network, and the Get posted to XAddrs
                    let s = String::from_utf8_lossy(b);
                    let _ = wsd::asked(&s, &me());
                    let _ = wsd::get_request(&s, &me());
                },
            },
        ]
    }
}

pub fn all() -> Vec<Target> {
    let mut v = link::targets();
    v.extend(ssh::targets());
    v.extend(smb::targets());
    v.extend(vpn::targets());
    v
}

mod vpn {
    use phai_crypto::x25519;
    use phai_fuzz::Target;
    use phai_vpn::conf::{encode_key, DeviceConfig, Ipv4Net, VpnConfig};
    use phai_vpn::engine::VpnEngine;
    use phai_vpn::wire::{
        build_initiation, consume_response, inner_ip_total_len, open_cookie_reply, seal_transport,
        verify_mac1,
    };
    use phai_vpn::{Tai64n, DEFAULT_MTU};
    use std::collections::HashSet;

    fn demo_engine() -> (VpnEngine, [u8; 32], [u8; 32]) {
        let srv_priv = [0x11; 32];
        let cli_priv = [0x22; 32];
        let psk = [0x33; 32];
        let mut cfg = VpnConfig::default();
        cfg.devices.push(DeviceConfig {
            name: "somchai-laptop".into(),
            user: "somchai".into(),
            public_key: x25519::public(&cli_priv),
            psk,
            ip: [10, 99, 0, 10],
            lan: None,
            auth: None,
            created: "2026-12-13".into(),
        });
        let mut allowed = HashSet::new();
        allowed.insert("somchai".to_string());
        let eng = VpnEngine::new(
            srv_priv,
            [0x44; 32],
            cfg,
            vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }],
            allowed,
            1_000,
        );
        (eng, cli_priv, psk)
    }

    pub fn targets() -> Vec<Target> {
        vec![
            Target {
                name: "vpn-wire",
                text: false,
                seeds: || {
                    let (mut eng, cli_priv, psk) = demo_engine();
                    let srv_pub = eng.server_public_key();
                    let ts = Tai64n::from_unix(1_797_120_000, 0);
                    let (init, st) =
                        build_initiation(&cli_priv, &srv_pub, &[0x55; 32], 1, ts, None).unwrap();
                    let resp = match eng.handle_udp(&init, &[203, 0, 113, 1, 0xc0, 0], 1_000, &[0x66; 32]) {
                        phai_vpn::engine::UdpOutcome::Reply(r) => r,
                        _ => Vec::new(),
                    };
                    let mut sess = consume_response(st, &psk, &resp, 1_000).unwrap();
                    let keepalive = seal_transport(&mut sess, &[], DEFAULT_MTU, 1_001).unwrap();
                    let mut ipv4 = vec![0u8; 40];
                    ipv4[0] = 0x45;
                    ipv4[3] = 40;
                    ipv4[8] = 64;
                    ipv4[9] = 6;
                    ipv4[12..16].copy_from_slice(&[10, 99, 0, 10]);
                    ipv4[16..20].copy_from_slice(&[10, 99, 0, 1]);
                    ipv4[22..24].copy_from_slice(&8443u16.to_be_bytes());
                    let data = seal_transport(&mut sess, &ipv4, DEFAULT_MTU, 1_001).unwrap();
                    vec![init.to_vec(), resp, keepalive, data, ipv4]
                },
                run: |b| {
                    let _ = inner_ip_total_len(b);
                    let _ = verify_mac1(&[0x11; 32], b);
                    let _ = open_cookie_reply(&[0x11; 32], 1, &[0x22; 16], b);
                    let (mut eng, cli_priv, psk) = demo_engine();
                    let srv_pub = eng.server_public_key();
                    let _ = eng.handle_udp(b, &[203, 0, 113, 1, 0xc0, 0], 1_005, &[0x77; 32]);
                    let _ = eng.encapsulate_from_tun(b, 1_005);
                    eng.set_force_under_load(true);
                    let _ = eng.handle_udp(b, &[203, 0, 113, 1, 0xc0, 0], 1_006, &[0x88; 32]);
                    let ts = Tai64n::from_unix(1_797_120_010, 0);
                    if let Some((init, st)) =
                        build_initiation(&cli_priv, &srv_pub, &[0x55; 32], 2, ts, None)
                    {
                        if let phai_vpn::engine::UdpOutcome::Reply(r) =
                            eng.handle_udp(&init, &[203, 0, 113, 1, 0xc0, 0], 1_010, &[0x66; 32])
                        {
                            let _ = consume_response(st, &psk, &r, 1_010);
                        } else {
                            let _ = consume_response(st, &psk, b, 1_010);
                        }
                    }
                },
            },
            Target {
                name: "vpn-conf",
                text: true,
                seeds: || {
                    let pk = encode_key(&[0x22; 32]);
                    let psk = encode_key(&[0x33; 32]);
                    vec![
                        format!(
                            "port = 51820\nendpoint = vpn.home.arpa:51820\nsubnet = 10.99.0.1/24\n\
                             reach = office-lan\nallow-groups = vpn admins\nauth = password\n\
                             [device d1]\nuser = somchai\npublic-key = {pk}\npsk = {psk}\nip = 10.99.0.10\n"
                        )
                        .into_bytes(),
                        b"JBSWY3DPEHPK3PXP".to_vec(),
                    ]
                },
                run: |b| {
                    let s = String::from_utf8_lossy(b);
                    if let Ok(cfg) = VpnConfig::parse(&s) {
                        let text = cfg.to_text();
                        assert_eq!(
                            VpnConfig::parse(&text).ok().as_ref(),
                            Some(&cfg),
                            "parsed VpnConfig must round-trip canonically"
                        );
                    }
                    let _ = phai_vpn::conf::decode_key(&s);
                    let _ = phai_vpn::totp::base32_decode(&s);
                },
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorded conversations are right when replayed to either side: the fuzzer's
    /// mutations start from inputs that get past the handshake.
    #[test]
    fn recorded_conversations_replay_past_the_handshake() {
        for joining in [true, false] {
            let (desk, server) = link::conversation(joining);
            assert!(!desk.is_empty() && !server.is_empty());
            rngs_again();
            let o = link::office();
            let mut peer = o.serve(Replay(&desk), link::IP, link::NOW, server_rng).expect("the Server takes the recorded Desktop");
            for _ in 0..3 {
                assert!(phai_link::files::Op::decode(&peer.link.recv().expect("a file request")).is_some());
            }
            rngs_again();
            let link = if joining {
                phai_link::office::join(Replay(&server), link::PIN, &phai_link::noise::Keys::from_private([1; 32]), "desk-1", desk_rng).map(|(l, _)| l)
            } else {
                phai_link::office::again(Replay(&server), &phai_link::noise::Keys::from_private([1; 32]), &link::kept(), desk_rng).map(|(l, _)| l)
            };
            let mut l = link.expect("the Desktop takes the recorded Server");
            for _ in 0..3 {
                assert!(l.recv().is_ok(), "an answer");
            }
        }
    }
}

#[cfg(test)]
mod smb_tests {
    use super::smb::*;
    use phai_smb::wire::{status, Header};

    /// The harness signs in on each dialect, and a recorded session, replayed and signed by it,
    /// gets answers that are not refusals of the signature: the mutations reach the commands.
    #[test]
    fn a_recorded_session_replays_signed() {
        let before = listing();
        for choice in 0..3u8 {
            let mut c = server();
            let (s, sid, _) = sign_in(&mut c, DIALECTS[choice as usize]).expect("signed in");
            let seed = (super::all().into_iter().find(|t| t.name == "smb-session").unwrap().seeds)();
            assert_eq!(seed.len(), 9);
            let one = &seed[choice as usize * 3];
            let mut ok = 0;
            for m in frames(&one[1..]) {
                let mut m = m.to_vec();
                sign_parts(&mut m, &s, sid);
                if let phai_smb::conn::Out::Send(r) = c.handle(&m) {
                    let st = Header::parse(&r).unwrap().status;
                    ok += (st == status::SUCCESS) as usize;
                }
            }
            assert!(ok >= 10, "dialect choice {choice}: {ok} answered SUCCESS");
        }
        assert_eq!(listing(), before);
    }
}
