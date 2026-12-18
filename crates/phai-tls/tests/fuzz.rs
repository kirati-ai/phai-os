//! phai-tls's certificate, part 4: fuzzing. Every reader of bytes from the other side gets random
//! and mutated input; none may panic, none may hang (each input has a time limit), and none may
//! gather without a ceiling. The generator is a fixed xorshift (lifted from phai-crypto's
//! tests/fuzz.rs), so a failure is found again by its round number.
//!
//! - The readers on their own: certificates (both readers), CRLs, certificate requests (PKCS #10),
//!   OCSP answers, DER, a ClientHello as the server reads it.
//! - Whole handshakes, deep: a fake server answers each real ClientHello with a flight made with the
//!   right keys (ServerHello; EncryptedExtensions, Certificate, CertificateVerify, Finished under the
//!   handshake keys) and changes one part of it before it is sealed, so the change reaches the
//!   parsers behind the AEAD. Both asking sides (`Tls::connect`, `phai_tls::connect`, the latter with
//!   TLS 1.2 too) and the answering side (`Tls::accept`, given changed ClientHellos).
//!
//! More rounds: PHAI_FUZZ_ROUNDS=1000000 cargo test -p phai-tls --release --test fuzz -- --nocapture

use phai_crypto::mac::{hkdf_extract_with, hmac, Hash};
use phai_crypto::{aes, ecdsa::Curve, p256, x25519, Sha256};
use phai_tls::client::prf;
use phai_tls::server::{parse_client_hello, ServerConfig};
use phai_tls::x509::{make_ca, make_crl, make_server};
use phai_tls::{cert, derive_secret_with, expand_label_with, Config, Revocation, Tls, Verify, Versions};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

// ---- the generator (as phai-crypto's) ---------------------------------------------------------------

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
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// Bytes that matter to DER and to TLS's lengths: tags, length forms, 0, the sign bit, all ones.
const SPECIAL: &[u8] = &[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x0b, 0x0f, 0x14, 0x16, 0x17, 0x30, 0x7f, 0x80, 0x81, 0x82, 0x84, 0xa0, 0xa3, 0xff];

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        let at = rng.below(b.len() + 1);
        let byte = if rng.below(2) == 0 { SPECIAL[rng.below(SPECIAL.len())] } else { rng.next() as u8 };
        match rng.below(7) {
            0 if at < b.len() => b[at] = byte,
            1 => b.insert(at, byte),
            2 if at < b.len() => {
                b.remove(at);
            }
            3 if at < b.len() => b[at] ^= 1 << rng.below(8),
            4 => b.truncate(at),
            5 if at + 2 < b.len() => {
                // a length field made large or zero
                let v = [0xff, 0x00, 0x7f, 0x80][rng.below(4)];
                b[at] = v;
                b[at + 1] = v;
            }
            _ => {
                let n = rng.below(300);
                b.splice(at..at, std::iter::repeat_n(byte, n));
            }
        }
    }
    b
}

fn input(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    match rng.below(12) {
        0 => {
            let n = rng.below(600);
            rng.bytes(n)
        }
        1 => {
            let n = seed.len();
            rng.bytes(n)
        }
        _ => mutate(rng, seed),
    }
}

/// Rounds for the readers on their own (5 times this) and for whole handshakes (this): short by
/// default, so the suite stays under a minute; long by PHAI_FUZZ_ROUNDS.
fn rounds() -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(250)
}

/// Runs `f` on `n` inputs; each must end within `limit`. Prints the count, the slowest, the time.
fn fuzz(name: &str, n: usize, seed: u64, limit: Duration, mut f: impl FnMut(&mut Rng, usize)) {
    let mut rng = Rng(seed);
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    for i in 0..n {
        let t = Instant::now();
        f(&mut rng, i);
        let d = t.elapsed();
        assert!(d < limit, "{name}: round {i} took {d:?}");
        slowest = slowest.max(d);
    }
    println!("fuzz {name}: {n} inputs, no panic, slowest {slowest:?}, {:.1} s in all", start.elapsed().as_secs_f64());
}

// ---- the certificates every target uses ---------------------------------------------------------------

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

struct Pki {
    ca: Vec<u8>,
    ca_key: [u8; 32],
    leaf: Vec<u8>,
    key: [u8; 32],
}

fn pki() -> Pki {
    let ca = make_ca("Phai Fuzz CA", [7; 32], [1; 16], now()).expect("CA");
    let srv = make_server("Phai Fuzz CA", &ca.key, [9; 32], &["localhost".to_string()], &[], [2; 16], now()).expect("server cert");
    Pki { ca: ca.der, ca_key: ca.key, leaf: srv.der, key: srv.key }
}

// ---- the readers on their own ---------------------------------------------------------------------------

#[test]
fn certificates_crls_requests_and_der() {
    let p = pki();
    let crl = make_crl("Phai Fuzz CA", &p.ca_key, &[(vec![2; 16], now())], 1, now(), now() + 86400).expect("CRL");
    let req = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/csr/rsa2048.pem")).unwrap();
    let req_der = cert::pem_certificates(&req.replace("CERTIFICATE REQUEST", "CERTIFICATE")).pop().unwrap_or_default();
    let real: Vec<Vec<u8>> = ["github.com-0", "th.wikipedia.org-1", "www.microsoft.com-0"]
        .iter()
        .map(|n| std::fs::read(format!("{}/testdata/{n}.der", env!("CARGO_MANIFEST_DIR"))).unwrap())
        .collect();
    let seeds: Vec<&[u8]> = vec![&p.ca, &p.leaf, &crl, &req_der, &real[0], &real[1], &real[2]];
    let roots = vec![cert::Cert::parse(&p.ca).unwrap()];
    let issuer = cert::Cert::parse(&p.ca).unwrap();
    let leaf = cert::Cert::parse(&p.leaf).unwrap();
    fuzz("x509 + CRL + PKCS#10 + OCSP + DER", rounds() * 4, 0x9e3779b97f4a7c15, Duration::from_secs(2), |rng, _| {
        let k = rng.below(seeds.len());
        let b = input(rng, seeds[k]);
        if let Some(c) = cert::Cert::parse(&b) {
            let _ = c.matches("localhost");
            let _ = c.signed_by(&roots[0]);
            let _ = cert::check_chain(&[b.clone()], "localhost", &roots, now());
        }
        let _ = cert::check_chain(&[b.clone(), p.ca.clone()], "localhost", &roots, now());
        if let Some(c) = cert::Crl::parse(&b) {
            let _ = c.signed_by(&roots[0]);
        }
        let _ = cert::Request::parse(&b);
        if let Some(c) = cert::Cert::parse(&b) {
            let _ = (c.name(), c.issuer_name(), c.key_bits().len());
            let _ = c.ocsp.len() + c.crl.len();
        }
        let _ = cert::check_path(&[b.clone()], "localhost", &roots, now());
        let _ = phai_tls::client::revoke::ocsp_status(&b, &leaf, &issuer, now());
        let _ = phai_tls::client::revoke::crl_serials(&b, &issuer, now());
        let _ = phai_tls::client::der::items(&b);
        let _ = cert::items(&b);
    });
}

#[test]
fn a_client_hello_as_the_server_reads_it() {
    let mut seeds = Vec::new();
    // the hellos both asking sides send, caught by a fake that answers nothing
    let mut f = Fake::new(Flight::Silent, 0);
    let _ = Tls::connect_with(&mut f, "localhost", Verify::None, [3; 32], [4; 32], [5; 32]);
    seeds.push(f.hello().to_vec());
    let mut f = Fake::new(Flight::Silent, 0);
    let _ = phai_tls::connect(&mut f, "www.example.com", &Config::default());
    seeds.push(f.hello().to_vec());
    fuzz("ClientHello (parse_client_hello)", rounds() * 20, 0x51ed270b27bb1c3d, Duration::from_secs(1), |rng, _| {
        let k = rng.below(seeds.len());
        let b = input(rng, &seeds[k]);
        let _ = parse_client_hello(&b);
    });
}

// ---- a fake server, answering each real ClientHello ---------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Flight {
    /// Nothing: to catch the hello.
    Silent,
    /// TLS 1.3 with the right keys, one part changed before it is sealed.
    Tls13,
    /// TLS 1.2's plain flight (ServerHello, Certificate, ServerKeyExchange, ServerHelloDone), one part
    /// changed; then, to the client's key exchange, change_cipher_spec, Finished and data under the
    /// right keys (RFC 5288), one part changed before it is sealed.
    Tls12,
}

/// Byte streams to a client: what it writes is kept; what it reads is made from its ClientHello
/// the first time it reads, then the stream ends.
struct Fake {
    flight: Flight,
    rng: Rng,
    pki: Option<Pki>,
    from_client: Vec<u8>,
    out: Vec<u8>,
    at: usize,
    built: bool,
    /// TLS 1.2: the client's random and the flight as sent, for the second answer.
    second: Option<(Vec<u8>, Vec<u8>)>,
}

impl Fake {
    fn new(flight: Flight, seed: u64) -> Fake {
        Fake { flight, rng: Rng(seed | 1), pki: None, from_client: Vec::new(), out: Vec::new(), at: 0, built: false, second: None }
    }
    fn hello(&self) -> &[u8] {
        let n = u16::from_be_bytes([self.from_client[3], self.from_client[4]]) as usize;
        &self.from_client[5..5 + n]
    }
}

impl Write for Fake {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.from_client.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Fake {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.built && self.from_client.len() >= 5 {
            self.built = true;
            if self.flight != Flight::Silent {
                let ch = self.hello().to_vec();
                let pki = self.pki.take().unwrap_or_else(pki);
                self.out = match self.flight {
                    Flight::Tls13 => flight13(&mut self.rng, &ch, &pki),
                    _ => {
                        let (out, sent) = flight12(&mut self.rng, &ch, &pki);
                        self.second = Some((ch.clone(), sent));
                        out
                    }
                };
            }
        }
        // TLS 1.2: once the flight is read and the client has answered, the second answer
        if self.at == self.out.len() {
            if let Some((ch, sent)) = self.second.take() {
                let hello_len = 5 + self.hello().len();
                let after = self.from_client[hello_len..].to_vec();
                let more = second12(&mut self.rng, &ch, &sent, &after);
                self.out.extend_from_slice(&more);
            }
        }
        let n = buf.len().min(self.out.len() - self.at);
        buf[..n].copy_from_slice(&self.out[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

fn msg(typ: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![typ];
    m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    m.extend_from_slice(body);
    m
}

fn v16(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u16).to_be_bytes()[..], b].concat()
}

fn v24(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u32).to_be_bytes()[1..], b].concat()
}

fn plain(typ: u8, body: &[u8]) -> Vec<u8> {
    [&[typ, 3, 3][..], &v16(body)].concat()
}

fn der_sig(r: &[u8], s: &[u8]) -> Vec<u8> {
    let int = |x: &[u8]| {
        let mut x: Vec<u8> = x.iter().copied().skip_while(|&b| b == 0).collect();
        if x.first().is_none_or(|&b| b & 0x80 != 0) {
            x.insert(0, 0);
        }
        [&[2, x.len() as u8][..], &x].concat()
    };
    let body = [int(r), int(s)].concat();
    [&[0x30, body.len() as u8][..], &body].concat()
}

/// `data` as a Brotli stream of one uncompressed meta-block (RFC 7932 9.2), then the empty last one.
fn brotli_stored(data: &[u8]) -> Vec<u8> {
    let n = data.len() - 1;
    let mut bits: Vec<u8> = vec![0, 0, 0, 0]; // WBITS 16, ISLAST 0, MNIBBLES 4
    bits.extend((0..16).map(|b| ((n >> b) & 1) as u8));
    bits.push(1); // ISUNCOMPRESSED
    let mut out = vec![0u8; bits.len().div_ceil(8)];
    for (i, bit) in bits.iter().enumerate() {
        out[i / 8] |= bit << (i % 8);
    }
    out.extend_from_slice(data);
    out.push(0b11); // ISLAST, ISLASTEMPTY
    out
}

/// The client's X25519 share in its hello (none: zeros, and the flight will not decrypt).
fn x25519_share(ch: &[u8]) -> [u8; 32] {
    parse_client_hello(ch).and_then(|h| h.shares.into_iter().find(|(g, _)| *g == 0x1d)).and_then(|(_, k)| k.try_into().ok()).unwrap_or([0; 32])
}

/// What a changed flight looks like: one message changed, or the run of them, or the records.
fn change(rng: &mut Rng, msgs: &mut [Vec<u8>]) -> bool {
    if rng.below(16) == 0 {
        return false; // the flight as it is: the handshake must pass
    }
    let i = rng.below(msgs.len());
    msgs[i] = if rng.below(4) == 0 {
        // the body changed, the header kept right
        let body = mutate(rng, &msgs[i][4..]);
        msg(msgs[i][0], &body)
    } else {
        mutate(rng, &msgs[i])
    };
    true
}

fn flight13(rng: &mut Rng, ch: &[u8], pki: &Pki) -> Vec<u8> {
    let h = Hash::Sha256;
    let secret = [0x33u8; 32];
    let shared = x25519::x25519(&secret, &x25519_share(ch));
    let sid = parse_client_hello(ch).map(|c| c.session_id).unwrap_or_default();
    let mut sh = vec![3, 3];
    sh.extend_from_slice(&[0x5a; 32]);
    sh.push(sid.len() as u8);
    sh.extend_from_slice(&sid);
    sh.extend_from_slice(&[0x13, 0x01, 0]);
    let exts = [&[0, 43][..], &v16(&[3, 4]), &[0, 51], &v16(&[&[0, 0x1d][..], &v16(&x25519::public(&secret))].concat())].concat();
    sh.extend_from_slice(&v16(&exts));
    let mut sh = msg(2, &sh);

    let mut transcript = [ch, &sh].concat();
    let empty = Sha256::digest(&[]);
    let early = hkdf_extract_with(h, &[], &[0; 32]);
    let hs = hkdf_extract_with(h, &derive_secret_with(h, &early, "derived", &empty), &shared);
    let s_hs = derive_secret_with(h, &hs, "s hs traffic", &Sha256::digest(&transcript));
    let ee = msg(8, &v16(&[]));
    let cert = msg(11, &[&[0][..], &v24(&[v24(&pki.leaf), vec![0, 0]].concat())].concat());
    // a third of the flights send it compressed (RFC 8879, Brotli), as the hello asks
    let cert = if rng.below(3) == 0 {
        let body = &cert[4..];
        let stream = brotli_stored(body);
        msg(25, &[&[0, 2][..], &(body.len() as u32).to_be_bytes()[1..], &v24(&stream)].concat())
    } else {
        cert
    };
    transcript.extend_from_slice(&ee);
    transcript.extend_from_slice(&cert);
    let mut content = vec![0x20u8; 64];
    content.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
    content.extend_from_slice(&Sha256::digest(&transcript));
    let (r, s) = p256::sign(&pki.key, &Sha256::digest(&content)).unwrap();
    let cv = msg(15, &[&[4, 3][..], &v16(&der_sig(&r, &s))].concat());
    transcript.extend_from_slice(&cv);
    let fk = expand_label_with(h, &s_hs, "finished", &[], 32);
    let fin = msg(20, &hmac(h, &fk, &Sha256::digest(&transcript)));
    let mut msgs = vec![ee, cert, cv, fin];

    // one part changed: the ServerHello (plain), a message, or how the records are cut
    let part = rng.below(8);
    if part == 0 {
        sh = mutate(rng, &sh);
    } else {
        change(rng, &mut msgs);
    }
    let key = expand_label_with(h, &s_hs, "key", &[], 16);
    let iv = expand_label_with(h, &s_hs, "iv", &[], 12);
    let mut out = plain(22, &sh);
    if rng.below(2) == 0 {
        out.extend_from_slice(&plain(20, &[1])); // middlebox compatibility (D.4)
    }
    let all = msgs.concat();
    // records of random sizes, now and then an empty one or another type inside
    let mut chunks = Vec::new();
    let mut p = 0;
    while p < all.len() {
        let n = if rng.below(3) == 0 { 1 + rng.below(64) } else { all.len() - p };
        chunks.push((22u8, all[p..(p + n).min(all.len())].to_vec()));
        p += n;
    }
    if part == 1 {
        let at = rng.below(chunks.len() + 1);
        let (typ, n) = ([21u8, 22, 23, 0, 99][rng.below(5)], rng.below(4));
        chunks.insert(at, (typ, rng.bytes(n)));
    }
    for (seq, (typ, data)) in chunks.into_iter().enumerate() {
        let mut inner = data;
        inner.push(typ);
        inner.extend(std::iter::repeat_n(0, if rng.below(4) == 0 { rng.below(40) } else { 0 }));
        let head = [23u8, 3, 3, ((inner.len() + 16) >> 8) as u8, (inner.len() + 16) as u8];
        let mut nonce: [u8; 12] = iv.clone().try_into().unwrap();
        for (i, b) in (seq as u64).to_be_bytes().iter().enumerate() {
            nonce[4 + i] ^= b;
        }
        out.extend_from_slice(&head);
        out.extend_from_slice(&aes::gcm_seal(&key, &nonce, &head, &inner));
    }
    if part == 2 {
        out = mutate(rng, &out); // the records themselves
    }
    out
}

/// The flight as sealed bytes, and its handshake messages as sent (for the transcript).
fn flight12(rng: &mut Rng, ch: &[u8], pki: &Pki) -> (Vec<u8>, Vec<u8>) {
    let client_random = ch.get(6..38).unwrap_or(&[0; 32]).to_vec();
    let server_random = [0x5au8; 32];
    let mut sh = vec![3, 3];
    sh.extend_from_slice(&server_random);
    sh.push(0);
    sh.extend_from_slice(&[0xc0, 0x2b, 0]);
    sh.extend_from_slice(&v16(&[&[0, 23][..], &v16(&[]), &[0xff, 0x01], &v16(&[0]), &[0, 11], &v16(&[1, 0])].concat()));
    let sh = msg(2, &sh);
    let cert = msg(11, &v24(&v24(&pki.leaf)));
    let c = Curve::p256();
    let point = c.public(&c.secret(&[0x42; 32]).unwrap());
    let params = [&[3, 0, 0x17, point.len() as u8][..], &point].concat();
    let signed = [&client_random[..], &server_random, &params].concat();
    let (r, s) = p256::sign(&pki.key, &Sha256::digest(&signed)).unwrap();
    let ske = msg(12, &[&params[..], &[4, 3], &v16(&der_sig(&r, &s))].concat());
    let mut msgs = vec![sh, cert, ske, msg(14, &[])];
    change(rng, &mut msgs);
    let all = msgs.concat();
    let mut out = Vec::new();
    for c in all.chunks(1 + rng.below(all.len().max(1))) {
        out.extend_from_slice(&plain(22, c));
    }
    if rng.below(8) == 0 {
        out = mutate(rng, &out);
    }
    (out, all)
}

/// TLS 1.2's second answer (RFC 5246 7.3): from the client's key exchange (its first record after
/// the hello), the extended master secret (RFC 7627, asked for in our hello), the keys of
/// TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256 (RFC 5289) and the client's Finished as it must be:
/// change_cipher_spec, our Finished, a line of data and close_notify, one of them changed before it
/// is sealed (or the records after), so the change reaches what reads behind the AEAD.
fn second12(rng: &mut Rng, ch: &[u8], sent: &[u8], after: &[u8]) -> Vec<u8> {
    let h = Hash::Sha256;
    // the client's first record after its hello: its ClientKeyExchange
    let Some(len) = after.get(3..5).map(|l| u16::from_be_bytes([l[0], l[1]]) as usize) else { return Vec::new() };
    let Some(cke) = after.get(5..5 + len) else { return Vec::new() };
    if after[0] != 22 || cke.first() != Some(&16) || cke.len() < 5 {
        return Vec::new();
    }
    let peer = &cke[5..];
    let Some(mut pre) = Curve::p256().shared(&Curve::p256().secret(&[0x42; 32]).unwrap(), peer) else { return Vec::new() };
    let mut transcript = [ch, sent, cke].concat();
    let master = prf(h, &pre, "extended master secret", &h.digest(&transcript), 48);
    pre.fill(0);
    let (client_random, server_random) = (ch.get(6..38).unwrap_or(&[0; 32]), [0x5au8; 32]);
    let kb = prf(h, &master, "key expansion", &[&server_random[..], client_random].concat(), 40);
    let (key, iv) = (&kb[16..32], &kb[36..40]);
    transcript.extend_from_slice(&msg(20, &prf(h, &master, "client finished", &h.digest(&transcript), 12)));
    let fin = msg(20, &prf(h, &master, "server finished", &h.digest(&transcript), 12));
    let mut recs: Vec<(u8, Vec<u8>)> = vec![(22, fin), (23, b"hello".to_vec()), (21, vec![1, 0])];
    if rng.below(16) != 0 {
        let i = rng.below(recs.len());
        match rng.below(4) {
            0 => {
                let any = rng.next() as u8;
                recs[i].0 = [20, 21, 22, 23, 24, any][rng.below(6)]
            }
            1 => {
                let typ = [0, 4, 20, 24, rng.next() as u8][rng.below(5)];
                let n = rng.below(40);
                recs.insert(i, (22, msg(typ, &rng.bytes(n))))
            }
            _ => recs[i].1 = mutate(rng, &recs[i].1),
        }
    }
    let mut out = plain(20, &[1]);
    for (seq, (typ, data)) in recs.iter().enumerate() {
        let mut n = [0u8; 12];
        n[..4].copy_from_slice(iv);
        n[4..].copy_from_slice(&(seq as u64).to_be_bytes());
        let mut aad = (seq as u64).to_be_bytes().to_vec();
        aad.extend_from_slice(&[*typ, 3, 3, (data.len() >> 8) as u8, data.len() as u8]);
        out.extend_from_slice(&plain(*typ, &[&n[4..], &aes::gcm_seal(key, &n, &aad, data)[..]].concat()));
    }
    if rng.below(8) == 0 {
        out = mutate(rng, &out);
    }
    out
}

#[test]
fn the_asking_side_tls_connect_deep() {
    let ca = pki().ca;
    let mut passed = 0;
    fuzz("Tls::connect (TLS 1.3, sealed with the right keys)", rounds(), 0x2545f4914f6cdd1d, Duration::from_secs(5), |rng, i| {
        let mut f = Fake::new(Flight::Tls13, rng.next() ^ i as u64);
        if let Ok(mut t) = Tls::connect_with(&mut f, "localhost", Verify::Roots(vec![cert::Cert::parse(&ca).unwrap()]), [3; 32], [4; 32], [5; 32]) {
            passed += 1;
            let mut b = [0u8; 16];
            let _ = t.read(&mut b);
        }
    });
    // the rounds left as they were must pass, or the fake is not reaching deep
    assert!(passed > 0, "no handshake passed: the fake server is wrong");
    println!("  {passed} handshakes passed whole");
}

#[test]
fn the_asking_side_phai_tls_connect_deep() {
    let ca = pki().ca;
    for (flight, versions, name, seed) in [(Flight::Tls13, Versions::Both, "phai_tls::connect (TLS 1.3)", 0x5851f42d4c957f2du64), (Flight::Tls12, Versions::Only12, "phai_tls::connect (TLS 1.2)", 0x14057b7ef767814f)] {
        let cfg = Config { roots: Some(vec![cert::Cert::parse(&ca).unwrap()]), revocation: Revocation::Off, versions, ..Default::default() };
        let mut passed = 0;
        // PHAI_FUZZ_WHY=1: why the others were refused, most often first (to tell a stricter reader
        // from one that refuses good handshakes)
        let mut why: std::collections::BTreeMap<String, usize> = Default::default();
        fuzz(name, rounds(), seed, Duration::from_secs(5), |rng, i| {
            let mut f = Fake::new(flight, rng.next() ^ i as u64);
            match phai_tls::connect(&mut f, "localhost", &cfg) {
                Ok(mut t) => {
                    passed += 1;
                    let mut b = [0u8; 16];
                    let _ = t.read(&mut b);
                }
                Err(e) => {
                    let e = e.to_string();
                    *why.entry(e.split(" / ").last().unwrap_or(&e).chars().take(90).collect()).or_default() += 1;
                }
            }
        });
        // the rounds left as they were must pass, or the fake is not reaching deep
        assert!(passed > 0, "{name}: no handshake passed: the fake server is wrong");
        println!("  {passed} handshakes passed whole");
        if std::env::var_os("PHAI_FUZZ_WHY").is_some() {
            let mut w: Vec<_> = why.into_iter().collect();
            w.sort_by(|a, b| b.1.cmp(&a.1));
            for (e, n) in w.iter().take(25) {
                println!("    {n:6} {e}");
            }
        }
    }
}

/// The answering side, given changed ClientHellos (and what follows them changed too).
#[test]
fn the_answering_side_tls_accept() {
    let p = pki();
    let cfg = ServerConfig { chain: vec![p.leaf.clone()], key: p.key, alpn: vec!["http/1.1".into()] };
    let mut f = Fake::new(Flight::Silent, 0);
    let _ = Tls::connect_with(&mut f, "localhost", Verify::None, [3; 32], [4; 32], [5; 32]);
    let hello = f.from_client.clone();
    fuzz("Tls::accept (ClientHello and records)", rounds() * 4, 0x369dea0f31a53f85, Duration::from_secs(5), |rng, _| {
        let mut io = Fake::new(Flight::Silent, 0);
        io.built = true;
        io.out = input(rng, &hello);
        if rng.below(4) == 0 {
            let n = rng.below(200);
            io.out.extend(rng.bytes(n));
        }
        let _ = Tls::accept(&mut io, &cfg);
    });
}

// ---- ceilings: nothing gathered without one -----------------------------------------------------------

/// A server that sends a ServerHello whose length says 16 MiB and then records without end: each
/// asking side stops at its ceiling (1 MiB), it does not gather the 16 MiB or wait forever.
struct Endless {
    sent: usize,
    from_client: Vec<u8>,
    tls12: bool,
}

impl Write for Endless {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.from_client.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // every record a handshake record of 16 KiB; the first starts a message of 0xffffff bytes
        let rec = 5 + 16384;
        let mut n = 0;
        while n < buf.len() {
            let at = self.sent % rec;
            let byte = match at {
                0 => 22,
                1 | 2 => 3,
                3 => 0x40,
                4 => 0,
                5 if self.sent < rec => 2,
                6..=8 if self.sent < rec => 0xff,
                _ => 0,
            };
            buf[n] = byte;
            n += 1;
            self.sent += 1;
            if self.sent > 64 << 20 {
                return Ok(0); // 64 MiB: the ceiling was not kept
            }
        }
        let _ = self.tls12;
        Ok(n)
    }
}

#[test]
fn a_handshake_message_that_never_ends_is_cut_at_the_ceiling() {
    let mut e = Endless { sent: 0, from_client: Vec::new(), tls12: false };
    let r = Tls::connect_with(&mut e, "localhost", Verify::None, [3; 32], [4; 32], [5; 32]);
    assert!(r.is_err());
    assert!(e.sent < 2 << 20, "Tls::connect read {} bytes", e.sent);
    let mut e = Endless { sent: 0, from_client: Vec::new(), tls12: false };
    let r = phai_tls::connect(&mut e, "localhost", &Config::default());
    assert!(r.is_err());
    assert!(e.sent < 2 << 20, "phai_tls::connect read {} bytes", e.sent);
    // the answering side too: a ClientHello that never ends
    let p = pki();
    let cfg = ServerConfig { chain: vec![p.leaf], key: p.key, alpn: vec![] };
    let mut e = Endless { sent: 0, from_client: Vec::new(), tls12: false };
    assert!(Tls::accept(&mut e, &cfg).is_err());
    assert!(e.sent < 2 << 20, "Tls::accept read {} bytes", e.sent);
}
