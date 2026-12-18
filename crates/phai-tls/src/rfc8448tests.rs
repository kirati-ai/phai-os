//! RFC 8448 (Example Handshake Traces for TLS 1.3), replayed: every secret, key, IV, Finished,
//! CertificateVerify and record of its sections 3 to 7 checked against what phai-tls computes.
//! The traces are `testdata/rfc8448.txt` (every labelled octet string of the RFC, as
//! `tools/rfc8448.py` took them out of rfc-editor.org's text).
//!
//! Section 3: a full handshake with an RSA certificate; 4: resumption with a PSK, a binder and
//! 0-RTT data; 5: a HelloRetryRequest to P-256; 6: the client proving itself with a certificate;
//! 7: middlebox compatibility (session id, change_cipher_spec). The records are opened and sealed
//! with phai-tls's own record keys (`Keys`), so the nonce, the additional data and the inner type
//! are the RFC's to the byte.

use super::*;
use phai_crypto::ecdsa::Curve;
use phai_crypto::hex;

static DATA: &str = include_str!("../testdata/rfc8448.txt");

/// One labelled octet string: section, step (its title, `#2` for a second step of that name), label.
pub(crate) fn v(sec: &str, step: &str, label: &str) -> Vec<u8> {
    try_v(sec, step, label).unwrap_or_else(|| panic!("RFC 8448 {sec} | {step} | {label}: not in the traces"))
}

pub(crate) fn try_v(sec: &str, step: &str, label: &str) -> Option<Vec<u8>> {
    DATA.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let p: Vec<&str> = l.split(" | ").collect();
        (p.len() == 4 && p[0] == sec && p[1] == step && p[2] == label).then(|| unhex(p[3]))
    })
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

/// The records of a section in the order they were sent: who sent it, its payload, the whole record.
pub(crate) fn records(sec: &str) -> Vec<(bool, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    let mut payload: Option<Vec<u8>> = None;
    for l in DATA.lines().filter(|l| !l.starts_with('#')) {
        let p: Vec<&str> = l.split(" | ").collect();
        if p.len() != 4 || p[0] != sec || !p[1].contains(" send ") {
            continue;
        }
        match p[2] {
            "payload" => payload = Some(unhex(p[3])),
            "complete record" => out.push((p[1].starts_with("server"), payload.take().expect("payload first"), unhex(p[3]))),
            _ => {}
        }
    }
    out
}

/// The handshake messages in a run of bytes.
fn messages(mut b: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while b.len() >= 4 {
        let n = 4 + u24(&b[1..]);
        out.push(b[..n].to_vec());
        b = &b[n..];
    }
    assert!(b.is_empty(), "a handshake message cut short");
    out
}

/// Checks that our key and IV from `secret` are the RFC's for this step.
fn keys_are(sec: &str, step: &str, secret: &[u8]) -> Keys {
    let k = Keys::new(AES_128_GCM_SHA256, secret);
    if let Some(key) = try_v(sec, step, "key expanded") {
        assert_eq!(k.key, key, "{sec}: {step}: key");
        assert_eq!(k.iv.to_vec(), v(sec, step, "iv expanded"), "{sec}: {step}: iv");
    }
    k
}

/// A protected record (5.2) as the RFC wrote it: opened by our keys to its payload and inner type,
/// and sealed again by a second copy of the same keys to the same bytes.
fn open_and_seal(keys: &mut Keys, again: &mut Keys, payload: &[u8], record: &[u8]) -> u8 {
    assert_eq!(record[0], 23, "a protected record says application_data outside");
    let inner = keys.open(&record[..5], &record[5..]).expect("the RFC's record opens with our keys");
    let typ = *inner.last().expect("an inner type");
    assert_eq!(&inner[..inner.len() - 1], payload, "the opened record is the RFC's payload");
    assert_eq!(again.seal(&record[..5], &inner), record[5..].to_vec(), "sealed again to the RFC's bytes");
    typ
}

/// The whole of one section's trace: the key exchange, the key schedule, each record and the
/// proofs (CertificateVerify, Finished, the PSK binder).
fn replay(sec: &str) -> usize {
    let h = Hash::Sha256;
    let checked = std::cell::Cell::new(0usize);
    let eq = |what: &str, ours: &[u8], theirs: Vec<u8>| {
        assert_eq!(hex(ours), hex(&theirs), "RFC 8448 {sec}: {what}");
        checked.set(checked.get() + 1);
    };

    // the key exchange: each side's public key from its private one, the same shared secret
    let p256 = sec == "5";
    let group = if p256 { "P-256" } else { "x25519" };
    let cs = v(sec, &format!("client create an ephemeral {group} key pair"), "private key");
    let ss = v(sec, &format!("server create an ephemeral {group} key pair"), "private key");
    let cp = v(sec, &format!("client create an ephemeral {group} key pair"), "public key");
    let sp = v(sec, &format!("server create an ephemeral {group} key pair"), "public key");
    let cp_all = cp.clone();
    let shared = if p256 {
        let c = Curve::p256();
        eq("client's P-256 public key", &c.public(&cs), cp.clone());
        eq("server's P-256 public key", &c.public(&ss), sp.clone());
        let a = c.shared(&cs, &sp).expect("P-256 shared");
        eq("P-256 the other way", &c.shared(&ss, &cp).expect("P-256 shared"), a.clone());
        a
    } else {
        let (cs, ss): ([u8; 32], [u8; 32]) = (cs.try_into().unwrap(), ss.try_into().unwrap());
        eq("client's X25519 public key", &x25519::public(&cs), cp.clone());
        eq("server's X25519 public key", &x25519::public(&ss), sp.clone());
        let a = x25519::x25519(&cs, &sp.clone().try_into().unwrap());
        eq("X25519 the other way", &x25519::x25519(&ss, &cp.try_into().unwrap()), a.to_vec());
        a.to_vec()
    };
    eq("the (EC)DHE shared secret", &shared, v(sec, "server extract secret \"handshake\"", "IKM"));

    // the early secret: from zeros, or (4) from the PSK of section 3's ticket
    let who_early = if sec == "4" { "client" } else { "server" };
    let psk = v(sec, &format!("{who_early} extract secret \"early\""), "IKM");
    let early = hkdf_extract_with(h, &[], &psk);
    eq("early secret", &early, v(sec, &format!("{who_early} extract secret \"early\""), "secret"));
    let empty = h.digest(&[]);
    let derived = derive_secret_with(h, &early, "derived", &empty);
    let hs = hkdf_extract_with(h, &derived, &shared);
    eq("handshake secret", &hs, v(sec, "server extract secret \"handshake\"", "secret"));
    let master = hkdf_extract_with(h, &derive_secret_with(h, &hs, "derived", &empty), &[0u8; 32]);
    eq("master secret", &master, v(sec, "server extract secret \"master\"", "secret"));

    // the records in order, the transcript as it grows
    let mut transcript: Vec<u8> = Vec::new();
    let mut c_ap_wait: Option<Vec<u8>> = None;
    let (mut s_keys, mut s_again): (Option<Keys>, Option<Keys>) = (None, None);
    let (mut c_keys, mut c_again): (Option<Keys>, Option<Keys>) = (None, None);
    let (mut c_hs, mut s_hs) = (Vec::new(), Vec::new());
    let mut server_cert: Option<cert::Cert> = None;
    let mut client_cert: Option<cert::Cert> = None;
    let (mut server_done, mut client_done) = (false, false);
    if sec == "4" {
        // 0-RTT: the binder over the hello cut before its binders (4.2.11.2), then the early keys
        // the step "construct a ClientHello" gives the hello before its binders; the record, all of it
        let prefix = v(sec, "client calculate PSK binder", "ClientHello prefix");
        let ch = records(sec)[0].1.clone();
        assert_eq!(&ch[..prefix.len()], &prefix[..]);
        let mut ours = ch.clone();
        let n = ours.len();
        ours[n - 32..].fill(0);
        binder_patch(&mut ours, h, &early);
        eq("the PSK binder in the ClientHello", &ours, ch.clone());
        eq("the binder", &ours[n - 32..], v(sec, "client calculate PSK binder", "finished"));
        let c_e = derive_secret_with(h, &early, "c e traffic", &h.digest(&ch));
        eq("client early traffic secret", &c_e, v(sec, "client derive secret \"tls13 c e traffic\"", "expanded"));
        let e_exp = derive_secret_with(h, &early, "e exp master", &h.digest(&ch));
        eq("early exporter master secret", &e_exp, v(sec, "client derive secret \"tls13 e exp master\"", "expanded"));
        c_keys = Some(keys_are(sec, "client derive write traffic keys for early application data", &c_e));
        c_again = Some(Keys::new(AES_128_GCM_SHA256, &c_e));
    }
    for (from_server, payload, record) in records(sec) {
        let mut hs_bytes: Option<Vec<u8>> = None;
        match record[0] {
            22 => {
                assert_eq!(&record[5..], &payload[..], "a plain record carries its payload");
                hs_bytes = Some(payload.clone());
            }
            20 => assert_eq!(payload, [1], "change_cipher_spec is the one byte 1 (D.4)"),
            23 => {
                let (k, a) = if from_server { (&mut s_keys, &mut s_again) } else { (&mut c_keys, &mut c_again) };
                let typ = open_and_seal(k.as_mut().expect("keys for this record"), a.as_mut().expect("keys"), &payload, &record);
                checked.set(checked.get() + 1);
                if typ == 22 {
                    hs_bytes = Some(payload.clone());
                }
            }
            t => panic!("record type {t}"),
        }
        let Some(b) = hs_bytes else { continue };
        for m in messages(&b) {
            match (from_server, m[0]) {
                (false, 1) => {
                    // the hello as our server reads it (server.rs): TLS 1.3 and the client's share
                    let parsed = server::parse_client_hello(&m).expect("our server reads the RFC's ClientHello");
                    assert!(parsed.tls13, "{sec}: supported_versions read");
                    if !(sec == "5" && transcript.is_empty()) {
                        assert!(parsed.shares.iter().any(|(_, k)| *k == cp_all), "{sec}: the client's share read");
                    }
                }
                (true, 2) if m[6..38] == HRR_RANDOM => {
                    // 4.4.1: the first ClientHello becomes its hash in a message_hash message
                    let mut synthetic = vec![254, 0, 0, 32];
                    synthetic.extend_from_slice(&h.digest(&transcript));
                    transcript = synthetic;
                    assert_eq!(server_hello(&m, &m[39..39 + m[38] as usize], Versions::Only13, false, false).expect("our client reads the RFC's HelloRetryRequest").retry, true);
                }
                (true, 2) => {
                    let info = server_hello(&m, &m[39..39 + m[38] as usize], Versions::Only13, false, false).expect("our client reads the RFC's ServerHello");
                    assert_eq!(info.suite, AES_128_GCM_SHA256);
                    eq("the server's share as our client reads it", &info.share.expect("a key share").1, sp.clone());
                    transcript.extend_from_slice(&m);
                    let th = h.digest(&transcript);
                    c_hs = derive_secret_with(h, &hs, "c hs traffic", &th);
                    s_hs = derive_secret_with(h, &hs, "s hs traffic", &th);
                    eq("client handshake traffic secret", &c_hs, v(sec, "server derive secret \"tls13 c hs traffic\"", "expanded"));
                    eq("server handshake traffic secret", &s_hs, v(sec, "server derive secret \"tls13 s hs traffic\"", "expanded"));
                    s_keys = Some(keys_are(sec, "server derive write traffic keys for handshake data", &s_hs));
                    s_again = Some(Keys::new(AES_128_GCM_SHA256, &s_hs));
                    if sec != "4" {
                        c_keys = Some(keys_are(sec, "server derive read traffic keys for handshake data", &c_hs));
                        c_again = Some(Keys::new(AES_128_GCM_SHA256, &c_hs));
                    }
                    continue;
                }
                (from, 11) => {
                    let list = parse_certificates(&m[4..]);
                    assert_eq!(list.len(), 1, "{sec}: one certificate");
                    let c = cert::Cert::parse(&list[0]).expect("our reader takes the RFC's certificate");
                    assert!(crate::cert::Cert::parse(&list[0]).is_some(), "the one reader takes it");
                    if from {
                        server_cert = Some(c);
                    } else {
                        client_cert = Some(c);
                    }
                }
                (from, 15) => {
                    // 4.4.3: 64 spaces, the context string, a zero, the transcript hash so far
                    let mut content = vec![0x20u8; 64];
                    content.extend_from_slice(if from { b"TLS 1.3, server CertificateVerify\0" } else { b"TLS 1.3, client CertificateVerify\0" });
                    content.extend_from_slice(&h.digest(&transcript));
                    let scheme = u16::from_be_bytes([m[4], m[5]]);
                    use phai_crypto::rsa::Hash as H;
                    let alg = match scheme {
                        0x0804 => cert::SigAlg::RsaPss(H::Sha256),
                        0x0403 => cert::SigAlg::Ecdsa(H::Sha256),
                        s => panic!("{sec}: scheme {s:04x}"),
                    };
                    let sig = &m[8..];
                    let key = &if from { server_cert.as_ref() } else { client_cert.as_ref() }.expect("a certificate before").key;
                    assert!(cert::verify(key, alg, &content, sig), "{sec}: CertificateVerify ({scheme:04x}) holds");
                    let mut changed = content.clone();
                    changed[100] ^= 1;
                    assert!(!cert::verify(key, alg, &changed, sig), "a signature over another transcript fails");
                    checked.set(checked.get() + 1);
                }
                (from, 20) => {
                    let base = if from { &s_hs } else { &c_hs };
                    let who = if from { "server" } else { "client" };
                    let fk = expand_label_with(h, base, "finished", &[], 32);
                    eq(&format!("{who} finished key"), &fk, v(sec, &format!("{who} calculate finished \"tls13 finished\""), "expanded"));
                    let want = hmac(h, &fk, &h.digest(&transcript));
                    eq(&format!("{who} Finished"), &want, v(sec, &format!("{who} calculate finished \"tls13 finished\""), "finished"));
                    assert!(same(&want, &m[4..]), "the Finished in the record is the one we compute");
                    let mut wrong = want.clone();
                    wrong[31] ^= 0x80;
                    assert!(!same(&wrong, &m[4..]), "one bit off is refused");
                    transcript.extend_from_slice(&m);
                    if from {
                        server_done = true;
                        let th = h.digest(&transcript);
                        let c_ap = derive_secret_with(h, &master, "c ap traffic", &th);
                        let s_ap = derive_secret_with(h, &master, "s ap traffic", &th);
                        eq("client application traffic secret", &c_ap, v(sec, "server derive secret \"tls13 c ap traffic\"", "expanded"));
                        eq("server application traffic secret", &s_ap, v(sec, "server derive secret \"tls13 s ap traffic\"", "expanded"));
                        eq("exporter master secret", &derive_secret_with(h, &master, "exp master", &th), v(sec, "server derive secret \"tls13 exp master\"", "expanded"));
                        s_keys = Some(keys_are(sec, "server derive write traffic keys for application data", &s_ap));
                        s_again = Some(Keys::new(AES_128_GCM_SHA256, &s_ap));
                        // the client's application keys wait for its own Finished
                        c_ap_wait = Some(c_ap);
                    } else {
                        client_done = true;
                        let rm = derive_secret_with(h, &master, "res master", &h.digest(&transcript));
                        eq("resumption master secret", &rm, v(sec, "client derive secret \"tls13 res master\"", "expanded"));
                        let c_ap = c_ap_wait.take().expect("the client's application secret");
                        c_keys = Some(keys_are(sec, "client derive write traffic keys for application data", &c_ap));
                        c_again = Some(Keys::new(AES_128_GCM_SHA256, &c_ap));
                        if sec == "3" {
                            // 4.6.1: the ticket's PSK, which section 4 resumes with
                            let psk = expand_label_with(h, &rm, "resumption", &[0, 0], 32);
                            eq("the ticket's PSK", &psk, v(sec, "server generate resumption secret \"tls13 resumption\"", "expanded"));
                            eq("section 4 resumes with it", &psk, v("4", "client extract secret \"early\"", "IKM"));
                        }
                    }
                    continue;
                }
                (false, 5) => {
                    // EndOfEarlyData (4.5): in the transcript, then the client's handshake keys
                    transcript.extend_from_slice(&m);
                    c_keys = Some(keys_are(sec, "client derive write traffic keys for handshake data", &c_hs));
                    c_again = Some(Keys::new(AES_128_GCM_SHA256, &c_hs));
                    continue;
                }
                (true, 4) => {
                    assert!(server_done && client_done, "a ticket comes after the handshake");
                    continue; // NewSessionTicket is not in the transcript
                }
                (true, 8) | (true, 13) => {}
                (f, t) => panic!("{sec}: unexpected message {t} from {}", if f { "server" } else { "client" }),
            }
            transcript.extend_from_slice(&m);
        }
    }
    assert!(server_done && client_done, "{sec}: both Finished seen");
    checked.get()
}

#[test]
fn rfc8448_3_a_full_handshake_replayed() {
    let n = replay("3");
    assert!(n >= 20, "{n} values checked");
}

#[test]
fn rfc8448_4_resumption_with_a_psk_binder_and_early_data_replayed() {
    let n = replay("4");
    assert!(n >= 20, "{n} values checked");
}

#[test]
fn rfc8448_5_a_hello_retry_request_to_p256_replayed() {
    let n = replay("5");
    assert!(n >= 20, "{n} values checked");
}

#[test]
fn rfc8448_6_the_client_proves_itself_replayed() {
    let n = replay("6");
    assert!(n >= 20, "{n} values checked");
}

#[test]
fn rfc8448_7_middlebox_compatibility_replayed() {
    let n = replay("7");
    assert!(n >= 20, "{n} values checked");
}

#[test]
fn rfc8448_the_traces_are_whole() {
    // what tools/rfc8448.py took out: 538 strings, each as long as the RFC says
    let n = DATA.lines().filter(|l| !l.starts_with('#')).count();
    assert_eq!(n, 538);
    for s in ["3", "4", "5", "6", "7"] {
        assert!(records(s).len() >= 6, "section {s} has its records");
    }
}

// ---- the record layer's own rules, on the RFC's keys -----------------------------------------------

fn reading(bytes: Vec<u8>, keys: Option<Keys>) -> Tls<std::io::Cursor<Vec<u8>>> {
    Tls {
        io: std::io::Cursor::new(bytes),
        read_keys: keys,
        write_keys: None,
        hs_buf: Vec::new(),
        app_buf: Vec::new(),
        closed: false,
        suite: AES_128_GCM_SHA256,
        certificates: Vec::new(),
        root: None,
        group: X25519_GROUP,
        alpn: None,
        read_secret: Vec::new(),
        write_secret: Vec::new(),
        updates: (0, 0),
        tickets: Vec::new(),
        resumed: false,
        certificate_compressed: false,
        host: String::new(),
        res_master: Vec::new(),
        version: 0x0304,
        read_next: None,
        hs_done: true,
    }
}

fn server_app_keys() -> Keys {
    Keys::new(AES_128_GCM_SHA256, &v("3", "server derive secret \"tls13 s ap traffic\"", "expanded"))
}

/// 3's last server records (ticket, data, close_notify) read as a program reads them.
#[test]
fn rfc8448_3_the_servers_data_read_through_tls() {
    let server: Vec<_> = records("3").into_iter().filter(|r| r.0).collect();
    let bytes: Vec<u8> = server[2..].iter().flat_map(|r| r.2.clone()).collect();
    let mut t = reading(bytes, Some(server_app_keys()));
    let mut got = Vec::new();
    t.read_to_end(&mut got).expect("to close_notify");
    assert_eq!(got, server[3].1);
}

/// RFC 8446 5: after the keys change, a record that is not protected is refused, whatever its type:
/// a forged plain close_notify would end the data early and unseen, a plain KeyUpdate would turn
/// the keys. (Found 2026-12-17: both readers took them.)
#[test]
fn rfc8446_5_an_unprotected_record_after_the_keys_changed_is_refused() {
    let server: Vec<_> = records("3").into_iter().filter(|r| r.0).collect();
    for forged in [vec![21u8, 3, 3, 0, 2, 1, 0], vec![22, 3, 3, 0, 5, 24, 0, 0, 1, 0], vec![22, 3, 3, 0, 4, 4, 0, 0, 0]] {
        // after the ticket (a real protected record), the forged one
        let mut bytes = server[2].2.clone();
        bytes.extend_from_slice(&forged);
        let mut t = reading(bytes, Some(server_app_keys()));
        let mut got = Vec::new();
        let r = t.read_to_end(&mut got);
        assert!(r.is_err(), "{forged:02x?} was taken: {r:?}");
        assert!(got.is_empty());
    }
    // change_cipher_spec is the byte 1 alone
    let mut t = reading(vec![20, 3, 3, 0, 1, 2], None);
    assert!(t.read_one().is_err());
}

/// 5.4: the content type is the last byte that is not zero, however much padding follows; a
/// record of zeros only is refused.
#[test]
fn rfc8446_5_4_padding_of_any_length_is_taken_off() {
    for content in [vec![], vec![0u8, 0, 7], vec![1, 2, 3]] {
        for pad in [0usize, 1, 2, 31, 1000] {
            let mut inner = content.clone();
            inner.push(23);
            inner.extend(std::iter::repeat_n(0, pad));
            assert_eq!(inner_plaintext(inner), Some((23, content.clone())), "{content:?} + {pad}");
        }
    }
    assert_eq!(inner_plaintext(vec![0; 40]), None);
    assert_eq!(inner_plaintext(vec![]), None);
}

/// The time to compare two MACs, and to find the content type, does not follow the secret: one
/// that differs at its first byte takes as long as one at its last; padding of 1 byte as long as
/// padding of 16,000. Measured on 64 KiB so that a byte at a time would show; the slice compare
/// `==` (memcmp, which stops early) is the control, and must show it.
#[test]
fn compares_and_padding_take_the_same_steps() {
    use std::hint::black_box;
    use std::time::Instant;
    let n = 1 << 16;
    let a = vec![0x5au8; n];
    let (mut early, mut late) = (a.clone(), a.clone());
    early[0] ^= 1;
    late[n - 1] ^= 1;
    // the two cases measured in turn, so a warming cache or a clock that speeds up falls on both
    let ratio_of = |x: &dyn Fn() -> bool, y: &dyn Fn() -> bool| {
        let (mut tx, mut ty) = (Vec::new(), Vec::new());
        for i in 0..81 {
            for first in [i % 2 == 0, i % 2 == 1] {
                let s = Instant::now();
                black_box(if first { x() } else { y() });
                (if first { &mut tx } else { &mut ty }).push(s.elapsed().as_nanos());
            }
        }
        tx.sort();
        ty.sort();
        tx[40] as f64 / (ty[40] as f64).max(1.0)
    };
    let ratio = |f: &dyn Fn(&[u8]) -> bool| ratio_of(&|| f(black_box(&late)), &|| f(black_box(&early)));
    let control = ratio(&|b| black_box(&a[..]) == b);
    let ours = ratio(&|b| same(black_box(&a), b));
    println!("compare: same() late/early {ours:.2}, memcmp late/early {control:.1}");
    assert!(control > 5.0, "the control did not show its leak ({control:.2}): the machine is too busy to judge");
    assert!((0.5..2.0).contains(&ours), "same() follows where the MACs differ: {ours:.2}");

    let padded = |pad: usize| {
        let mut v = vec![1u8; n - pad];
        v.push(23);
        v.extend(std::iter::repeat_n(0, pad));
        v
    };
    let (short, long) = (padded(1), padded(16_000));
    let r = ratio_of(&|| inner_plaintext(black_box(long.clone())).is_some(), &|| inner_plaintext(black_box(short.clone())).is_some());
    println!("padding: 16,000 bytes / 1 byte {r:.2}");
    assert!((0.5..2.0).contains(&r), "the padding's length shows in the time: {r:.2}");
}
