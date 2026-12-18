use crate::cert::name_matches;

/// RFC 8446 4.2.3: in TLS 1.3 an ECDSA scheme names its curve and RSA signs with PSS only; TLS 1.2
/// (RFC 5246 7.4.1.4.1) names only the hash and allows PKCS #1 v1.5.
#[test]
fn rfc8446_4_2_3_a_scheme_goes_with_its_key() {
    use crate::cert::{Key, SigAlg};
    use crate::signature_alg as alg;
    use phai_crypto::rsa::{Hash, PublicKey};
    let (p256, p384) = (Key::P256(vec![4; 65]), Key::P384(vec![4; 97]));
    let rsa = Key::Rsa(PublicKey { n: vec![0xc5; 256], e: vec![1, 0, 1] });
    let ed = Key::Ed25519([9; 32]);
    assert_eq!(alg(&p256, 0x0403, false), Some(SigAlg::Ecdsa(Hash::Sha256)));
    assert_eq!(alg(&p384, 0x0503, false), Some(SigAlg::Ecdsa(Hash::Sha384)));
    assert_eq!(alg(&p384, 0x0403, false), None, "P-384 under ecdsa_secp256r1_sha256");
    assert_eq!(alg(&p256, 0x0503, false), None, "P-256 under ecdsa_secp384r1_sha384");
    assert_eq!(alg(&p256, 0x0603, false), None, "P-521's scheme");
    assert_eq!(alg(&rsa, 0x0401, false), None, "PKCS #1 v1.5 in a 1.3 CertificateVerify");
    assert_eq!(alg(&rsa, 0x0804, false), Some(SigAlg::RsaPss(Hash::Sha256)));
    assert_eq!(alg(&p256, 0x0804, false), None);
    assert_eq!(alg(&ed, 0x0807, false), Some(SigAlg::Ed25519));
    assert_eq!(alg(&rsa, 0x0807, false), None);
    // TLS 1.2: the hash alone
    assert_eq!(alg(&p384, 0x0403, true), Some(SigAlg::Ecdsa(Hash::Sha256)));
    assert_eq!(alg(&p256, 0x0603, true), Some(SigAlg::Ecdsa(Hash::Sha512)));
    assert_eq!(alg(&rsa, 0x0401, true), Some(SigAlg::RsaPkcs1(Hash::Sha256)));
    assert_eq!(alg(&rsa, 0x0403, true), None);
}
use super::expand_label;

#[test]
fn names_match_as_rfc_6125_says() {
    assert!(name_matches("example.com", "example.com"));
    assert!(name_matches("*.example.com", "www.example.com"));
    assert!(!name_matches("*.example.com", "example.com"), "a wildcard is one label");
    assert!(!name_matches("*.example.com", "a.b.example.com"), "never two labels");
    assert!(!name_matches("*.com", "example.com"), "never over a one-label suffix");
    assert!(!name_matches("w*.example.com", "www.example.com"), "only the whole leftmost label");
    assert!(!name_matches("", ""));
    assert!(!name_matches("*.*.example.com", "a.b.example.com"));
}

#[test]
fn expand_label_is_built_as_7_1_says() {
    // HkdfLabel for "key", 16 bytes, empty context: 00 10 | 09 "tls13 key" | 00; the output is
    // HKDF-Expand over it, so a different label or length gives a different key
    let s = vec![7u8; 32];
    let a = expand_label(phai_crypto::mac::Hash::Sha256, &s, "key", b"", 16);
    let b = expand_label(phai_crypto::mac::Hash::Sha256, &s, "iv", b"", 16);
    let mut info = vec![0, 16, 9];
    info.extend_from_slice(b"tls13 key");
    info.push(0);
    assert_eq!(a, phai_crypto::mac::hkdf_expand_with(phai_crypto::mac::Hash::Sha256, &s, &info, 16));
    assert_ne!(a, b);
}

// ---- chains made here, signed with P-256, every refusal tried -------------------------------

use crate::cert::{Cert, Problem};

/// The one chain check (cert.rs), as this file has always called it.
fn check_chain(certs: &[Vec<u8>], host: &str, now: i64, roots: &[Cert]) -> Result<Vec<Cert>, Problem> {
    crate::cert::check_path(certs, host, roots, now)
}

fn der(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    let n = body.len();
    if n < 0x80 {
        v.push(n as u8);
    } else if n < 0x100 {
        v.extend_from_slice(&[0x81, n as u8]);
    } else {
        v.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]);
    }
    v.extend_from_slice(body);
    v
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

fn name(cn: &str) -> Vec<u8> {
    seq(&[der(0x31, &seq(&[der(0x06, &[0x55, 4, 3]), der(0x0c, cn.as_bytes())]))])
}

fn utc(t: &str) -> Vec<u8> {
    der(0x17, t.as_bytes())
}

/// A certificate for `cn` with `key`'s public half, signed by `signer`.
fn cert(cn: &str, issuer: &str, key: &[u8; 32], signer: &[u8; 32], ca: bool, dns: &[&str], from: &str, to: &str) -> Vec<u8> {
    cert_x(cn, issuer, key, signer, ca, dns, from, to, vec![], 1)
}

#[allow(clippy::too_many_arguments)]
fn cert_x(cn: &str, issuer: &str, key: &[u8; 32], signer: &[u8; 32], ca: bool, dns: &[&str], from: &str, to: &str, extra: Vec<Vec<u8>>, serial: u8) -> Vec<u8> {
    let ecdsa_sha256 = seq(&[der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let public = phai_crypto::p256::public_key(key).unwrap();
    let spki = seq(&[
        seq(&[der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]), der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07])]),
        der(0x03, &[&[0u8][..], &public[..]].concat()),
    ]);
    let mut exts = vec![seq(&[der(0x06, &[0x55, 0x1d, 0x13]), der(0x04, &seq(&if ca { vec![der(0x01, &[0xff])] } else { vec![] }))])];
    exts.extend(extra);
    if !dns.is_empty() {
        let names: Vec<Vec<u8>> = dns.iter().map(|d| der(0x82, d.as_bytes())).collect();
        exts.push(seq(&[der(0x06, &[0x55, 0x1d, 0x11]), der(0x04, &seq(&names))]));
    }
    let tbs = seq(&[der(0xa0, &der(0x02, &[2])), der(0x02, &[serial]), ecdsa_sha256.clone(), name(issuer), seq(&[utc(from), utc(to)]), name(cn), spki, der(0xa3, &seq(&exts))]);
    let h = phai_crypto::Sha256::digest(&tbs);
    let (r, s) = phai_crypto::p256::sign(signer, &h).unwrap();
    let sig = phai_crypto::p256::der_signature(&r, &s);
    seq(&[tbs, ecdsa_sha256, der(0x03, &[&[0u8][..], &sig[..]].concat())])
}

const NOW: i64 = 1_800_000_000; // 2027-01-15
const FROM: &str = "260101000000Z";
const TO: &str = "280101000000Z";

#[test]
fn a_chain_is_checked_link_by_link() {
    let (root_k, mid_k, leaf_k, other_k) = ([1u8; 32], [2u8; 32], [3u8; 32], [4u8; 32]);
    let root = cert("Phai Root", "Phai Root", &root_k, &root_k, true, &[], FROM, TO);
    let mid = cert("Phai Mid", "Phai Root", &mid_k, &root_k, true, &[], FROM, TO);
    let leaf = cert("shop.example", "Phai Mid", &leaf_k, &mid_k, false, &["shop.example", "*.shop.example"], FROM, TO);
    let roots = vec![Cert::parse(&root).unwrap()];
    // good, in order and out of order, by name and by wildcard
    assert!(check_chain(&[leaf.clone(), mid.clone()], "shop.example", NOW, &roots).is_ok());
    assert!(check_chain(&[leaf.clone(), mid.clone()], "www.shop.example", NOW, &roots).is_ok());
    assert!(check_chain(&[leaf.clone(), root.clone(), mid.clone()], "shop.example", NOW, &roots).is_ok());
    // the wrong name
    assert!(matches!(check_chain(&[leaf.clone(), mid.clone()], "bank.example", NOW, &roots), Err(Problem::WrongName)));
    assert!(matches!(check_chain(&[leaf.clone(), mid.clone()], "a.b.shop.example", NOW, &roots), Err(Problem::WrongName)));
    // too early, too late
    assert!(matches!(check_chain(&[leaf.clone(), mid.clone()], "shop.example", 1_700_000_000, &roots), Err(Problem::NotYetValid)));
    assert!(matches!(check_chain(&[leaf.clone(), mid.clone()], "shop.example", 1_900_000_000, &roots), Err(Problem::Expired)));
    // the middle link missing: its issuer unknown
    assert!(matches!(check_chain(&[leaf.clone()], "shop.example", NOW, &roots), Err(Problem::Untrusted)));
    assert_eq!(Cert::parse(&leaf).unwrap().issuer_name(), "Phai Mid");
    // no roots, or another root
    assert!(matches!(check_chain(&[leaf.clone(), mid.clone()], "shop.example", NOW, &[]), Err(Problem::Untrusted)));
    // a middle link signed by someone else under the same name: refused
    let fake_mid = cert("Phai Mid", "Phai Root", &mid_k, &other_k, true, &[], FROM, TO);
    assert!(matches!(check_chain(&[leaf.clone(), fake_mid], "shop.example", NOW, &roots), Err(Problem::Untrusted)));
    // one byte of the server's certificate changed: its signature no longer holds
    let mut bent = leaf.clone();
    let at = bent.windows(12).position(|w| w == b"shop.example").unwrap();
    bent[at] = b'S';
    assert!(check_chain(&[bent, mid.clone()], "shop.example", NOW, &roots).is_err());
    // a server certificate used as a CA: refused
    let leaf_as_ca = cert("x.example", "shop.example", &other_k, &leaf_k, false, &["x.example"], FROM, TO);
    assert!(matches!(check_chain(&[leaf_as_ca, leaf.clone(), mid.clone()], "x.example", NOW, &roots), Err(Problem::Untrusted)));
    // a self-signed server certificate
    let own = cert("self.example", "self.example", &other_k, &other_k, false, &["self.example"], FROM, TO);
    assert!(matches!(check_chain(&[own], "self.example", NOW, &roots), Err(Problem::Untrusted)));
    // nothing, or garbage
    assert_eq!(check_chain(&[], "shop.example", NOW, &roots).err(), Some(Problem::NoCertificate));
    assert_eq!(check_chain(&[vec![0x30, 0x03, 1, 2]], "shop.example", NOW, &roots).err(), Some(Problem::Unreadable(0)));
}

#[test]
fn pem_bundles_are_read() {
    let k = [5u8; 32];
    let c = cert("Root", "Root", &k, &k, true, &[], FROM, TO);
    let b64 = {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for ch in c.chunks(3) {
            let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                s.push(if i <= ch.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        s
    };
    let lines: Vec<String> = b64.as_bytes().chunks(64).map(|l| String::from_utf8_lossy(l).into_owned()).collect();
    let pem = format!("junk\n-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n-----BEGIN CERTIFICATE-----\nnot base64!\n-----END CERTIFICATE-----\n", lines.join("\n"));
    let roots = super::roots::from_pem(pem.as_bytes());
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].name(), "Root");
}

#[test]
fn the_machines_roots_are_found() {
    // every machine Phai runs on has some; Windows' store and the Linux bundles hold over 50
    let n = super::roots::system().len();
    assert!(n > 20, "{n} roots");
}

#[test]
fn the_tls_1_2_prf_gives_the_known_answer() {
    // the P_SHA256 test vector circulated with RFC 5246 (secret, "test label", seed)
    let hx = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
    let out = super::prf(phai_crypto::mac::Hash::Sha256, &hx("9bbe436ba940f017b17652849a71db35"), "test label", &hx("a0ba9f936cda311827a6f796ffd5198c"), 100);
    assert_eq!(out[..16], hx("e3f229ba727be17b8d122620557cd453")[..]);
    assert_eq!(out.len(), 100);
}

// ---- revocation: OCSP answers and CRLs made and signed here --------------------------------

use super::revoke::{self, Revocation, Status};

fn signed(tbs: Vec<u8>, key: &[u8; 32]) -> Vec<u8> {
    let alg = seq(&[der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let (r, s) = phai_crypto::p256::sign(key, &phai_crypto::Sha256::digest(&tbs)).unwrap();
    let sig = phai_crypto::p256::der_signature(&r, &s);
    seq(&[tbs, alg, der(0x03, &[&[0u8][..], &sig[..]].concat())])
}

fn gt(t: &str) -> Vec<u8> {
    der(0x18, t.as_bytes())
}

/// An OCSPResponse about `leaf` (status bytes as given), signed with `key`, with `certs` inside.
fn ocsp(leaf: &Cert, issuer: &Cert, status: Vec<u8>, this: &str, next: &str, key: &[u8; 32], certs: Vec<Vec<u8>>) -> Vec<u8> {
    let sha1 = |b: &[u8]| phai_crypto::md::sha1(b).to_vec();
    let id = seq(&[seq(&[der(0x06, &[0x2b, 0x0e, 0x03, 0x02, 0x1a]), vec![5, 0]]), der(0x04, &sha1(leaf.issuer())), der(0x04, &sha1(issuer.key_bits())), der(0x02, &leaf.serial)]);
    let single = seq(&[id, status, gt(this), der(0xa0, &gt(next))]);
    let tbs = seq(&[der(0xa1, &name("Phai Root")), gt(this), seq(&[single])]);
    let mut basic = signed(tbs, key);
    if !certs.is_empty() {
        // [0] certs inside the BasicOCSPResponse, after the signature
        let inner = &basic[2..];
        let inner_len = if basic[1] < 0x80 { inner.to_vec() } else { basic[2 + (basic[1] & 0x7f) as usize..].to_vec() };
        let mut body = inner_len;
        body.extend_from_slice(&der(0xa0, &seq(&certs)));
        basic = der(0x30, &body);
    }
    let rb = seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01, 0x01]), der(0x04, &basic)]);
    seq(&[der(0x0a, &[0]), der(0xa0, &rb)])
}

const GOOD: [u8; 2] = [0x80, 0x00];

#[test]
fn ocsp_answers_are_believed_only_when_they_should_be() {
    let (root_k, leaf_k, other_k, resp_k) = ([1u8; 32], [3u8; 32], [4u8; 32], [6u8; 32]);
    let root = Cert::parse(&cert("Phai Root", "Phai Root", &root_k, &root_k, true, &[], FROM, TO)).unwrap();
    let leaf = Cert::parse(&cert("shop.example", "Phai Root", &leaf_k, &root_k, false, &["shop.example"], FROM, TO)).unwrap();
    let leaf2 = Cert::parse(&cert_x("two.example", "Phai Root", &leaf_k, &root_k, false, &["two.example"], FROM, TO, vec![], 2)).unwrap();
    let (this, next) = ("20270115000000Z", "20270122000000Z");
    let revoked = der(0xa1, &gt("20270110000000Z"));
    let st = |r: &[u8], c: &Cert| revoke::ocsp_status(r, c, &root, NOW).map(|x| x.0);
    // good, revoked, and until when
    let good = ocsp(&leaf, &root, GOOD.to_vec(), this, next, &root_k, vec![]);
    assert_eq!(revoke::ocsp_status(&good, &leaf, &root, NOW), Some((Status::Good, Some(super::der::days_from_civil(2027, 1, 22) * 86400))));
    assert_eq!(st(&ocsp(&leaf, &root, revoked.clone(), this, next, &root_k, vec![]), &leaf), Some(Status::Revoked));
    assert_eq!(st(&ocsp(&leaf, &root, vec![0x82, 0], this, next, &root_k, vec![]), &leaf), Some(Status::Unknown));
    // about another certificate, signed by someone else, too old, from the future: not believed
    assert_eq!(st(&good, &leaf2), None);
    assert_eq!(st(&ocsp(&leaf, &root, revoked.clone(), this, next, &other_k, vec![]), &leaf), None);
    assert_eq!(revoke::ocsp_status(&good, &leaf, &root, NOW + 30 * 86400), None);
    assert_eq!(st(&ocsp(&leaf, &root, GOOD.to_vec(), "20270201000000Z", "20270210000000Z", &root_k, vec![]), &leaf), None);
    // a responder the issuer delegated to (id-kp-OCSPSigning), and one it did not
    let eku = seq(&[der(0x06, &[0x55, 0x1d, 0x25]), der(0x04, &seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x09])]))]);
    let responder = cert_x("Phai OCSP", "Phai Root", &resp_k, &root_k, false, &[], FROM, TO, vec![eku], 9);
    assert_eq!(st(&ocsp(&leaf, &root, revoked.clone(), this, next, &resp_k, vec![responder.clone()]), &leaf), Some(Status::Revoked));
    let not_delegated = cert_x("Phai Web", "Phai Root", &resp_k, &root_k, false, &[], FROM, TO, vec![], 9);
    assert_eq!(st(&ocsp(&leaf, &root, revoked.clone(), this, next, &resp_k, vec![not_delegated]), &leaf), None);
    let self_made = cert_x("Phai OCSP", "Phai Root", &resp_k, &resp_k, false, &[], FROM, TO, vec![], 9);
    assert_eq!(st(&ocsp(&leaf, &root, revoked.clone(), this, next, &resp_k, vec![self_made]), &leaf), None);
    // garbage, and a responder's "try later"
    assert_eq!(st(&[0x30, 0x03, 0x0a, 0x01, 0x03], &leaf), None);
    assert_eq!(st(b"not der", &leaf), None);

    // the whole check: stapled answers, the modes
    let rev = ocsp(&leaf, &root, revoked, this, next, &root_k, vec![]);
    assert!(revoke::check(&leaf, &root, Some(&good), NOW, Revocation::Soft).is_ok());
    assert_eq!(revoke::check(&leaf, &root, Some(&rev), NOW, Revocation::Soft), Err(crate::cert::Problem::Revoked));
    assert!(revoke::check(&leaf, &root, Some(&rev), NOW, Revocation::Off).is_ok());
    // nowhere to ask (the test certificates name no responder, no CRL)
    assert!(revoke::check(&leaf, &root, None, NOW, Revocation::Soft).is_ok());
    assert_eq!(revoke::check(&leaf, &root, None, NOW, Revocation::Hard), Err(crate::cert::Problem::RevocationUnknown));
}

#[test]
fn crls_are_read_and_proven() {
    let (root_k, other_k) = ([1u8; 32], [4u8; 32]);
    let root = Cert::parse(&cert("Phai Root", "Phai Root", &root_k, &root_k, true, &[], FROM, TO)).unwrap();
    let alg = seq(&[der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let crl = |issuer: &str, key: &[u8; 32], next: &str| {
        let list = seq(&[seq(&[der(0x02, &[5]), utc("270101000000Z")]), seq(&[der(0x02, &[0x00, 0x80]), utc("270102000000Z")])]);
        signed(seq(&[der(0x02, &[1]), alg.clone(), name(issuer), utc("270115000000Z"), utc(next), list]), key)
    };
    let (set, until) = revoke::crl_serials(&crl("Phai Root", &root_k, "270122000000Z"), &root, NOW).unwrap();
    assert!(set.contains(&vec![5]) && set.contains(&vec![0x00, 0x80]) && !set.contains(&vec![1]));
    assert!(until > NOW);
    assert!(revoke::crl_serials(&crl("Phai Root", &other_k, "270122000000Z"), &root, NOW).is_none(), "signed by another");
    assert!(revoke::crl_serials(&crl("Other CA", &root_k, "270122000000Z"), &root, NOW).is_none(), "another issuer's");
    assert!(revoke::crl_serials(&crl("Phai Root", &root_k, "270114000000Z"), &root, NOW).is_none(), "past its nextUpdate");
    assert!(revoke::crl_serials(b"\x30\x00", &root, NOW).is_none());
}

#[test]
fn certificates_say_where_to_ask() {
    let k = [7u8; 32];
    let aia = seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x01, 0x01]), der(0x04, &seq(&[seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01]), der(0x86, b"http://ocsp.example/")]), seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x02]), der(0x86, b"http://ca.example/ca.der")])]))]);
    let dp = seq(&[der(0x06, &[0x55, 0x1d, 0x1f]), der(0x04, &seq(&[seq(&[der(0xa0, &der(0xa0, &der(0x86, b"http://crl.example/1.crl")))])]))]);
    let c = Cert::parse(&cert_x("a.example", "a.example", &k, &k, false, &["a.example"], FROM, TO, vec![aia, dp], 0x42)).unwrap();
    assert_eq!(c.ocsp, ["http://ocsp.example/"]);
    assert_eq!(c.crl, ["http://crl.example/1.crl"]);
    assert_eq!(c.serial, [0x42]);
    assert_eq!(c.key_bits().len(), 65);
    let req = revoke::ocsp_request(&c, &c);
    assert!(req.starts_with(&[0x30]) && req.ends_with(&[0x02, 0x01, 0x42]));
}

/// RFC 8448 3's records through the one record layer (`Tls`, which `Stream` wraps): the server's
/// encrypted flight read, the client's Finished and data written to the RFC's bytes, then a
/// ticket, data and close_notify read as `Read` gives them.
#[test]
fn rfc8448_3_records_through_the_asking_sides_stream() {
    use crate::rfc8448tests::{records, v};
    use crate::{Keys, Tls, AES_128_GCM_SHA256};
    use std::io::Cursor;
    use std::io::{Read, Write};
    let secret = |s: &str| v("3", &format!("server derive secret \"tls13 {s}\""), "expanded");
    let stream = |bytes: Vec<u8>, rd: Option<&str>, wr: Option<&str>| {
        let mut t = Tls::empty(Cursor::new(bytes), String::new());
        t.read_keys = rd.map(|s| Keys::new(AES_128_GCM_SHA256, &secret(s)));
        t.write_keys = wr.map(|s| Keys::new(AES_128_GCM_SHA256, &secret(s)));
        t.hs_done = rd == Some("s ap traffic") || wr == Some("c ap traffic");
        t
    };
    let recs = records("3");
    let (server, client): (Vec<_>, Vec<_>) = recs.iter().partition(|r| r.0);

    // the server's EncryptedExtensions to Finished, one protected record
    let mut st = stream(server[1].2.clone(), Some("s hs traffic"), None);
    st.read_record().expect("the RFC's record reads");
    assert_eq!(st.hs_buf, server[1].1);

    // the client's Finished under its handshake keys, then its data under the application keys
    let mut st = stream(Vec::new(), None, Some("c hs traffic"));
    st.write_record(22, &client[1].1, 0x0303).unwrap();
    assert_eq!(st.io.get_ref(), &client[1].2, "the client's Finished record");
    let mut st = stream(Vec::new(), None, Some("c ap traffic"));
    st.write_all(&client[2].1).unwrap();
    st.send_close().unwrap();
    let mut want = client[2].2.clone();
    want.extend_from_slice(&client[3].2);
    assert_eq!(st.io.get_ref(), &want, "the client's data and close_notify records");

    // the server's ticket, data and close_notify, as a program reads them
    let mut bytes = Vec::new();
    for r in &server[2..] {
        bytes.extend_from_slice(&r.2);
    }
    let mut st = stream(bytes, Some("s ap traffic"), None);
    let mut got = Vec::new();
    st.read_to_end(&mut got).expect("read to close_notify");
    assert_eq!(got, server[3].1, "the server's application data, the ticket and the alert taken aside");
}

/// RFC 8446 5: a plain record after the keys changed is refused, not taken as the end of the data
/// (found 2026-12-17); a change_cipher_spec after the handshake too.
#[test]
fn an_unprotected_record_after_the_keys_changed_is_refused() {
    use crate::rfc8448tests::{records, v};
    use crate::{Keys, Tls, AES_128_GCM_SHA256};
    use std::io::{Cursor, Read};
    let server: Vec<_> = records("3").into_iter().filter(|r| r.0).collect();
    for forged in [vec![21u8, 3, 3, 0, 2, 1, 0], vec![22, 3, 3, 0, 5, 24, 0, 0, 1, 0], vec![20, 3, 3, 0, 1, 1]] {
        let mut bytes = server[2].2.clone();
        bytes.extend_from_slice(&forged);
        let mut t = Tls::empty(Cursor::new(bytes), String::new());
        t.read_keys = Some(Keys::new(AES_128_GCM_SHA256, &v("3", "server derive secret \"tls13 s ap traffic\"", "expanded")));
        t.hs_done = true;
        let mut got = Vec::new();
        assert!(t.read_to_end(&mut got).is_err(), "{forged:02x?} was taken");
    }
}

/// A responder on 127.0.0.1 answering every POST with `answer` after `delay`; how many it was
/// asked is counted.
fn responder(answer: Vec<u8>, delay: std::time::Duration) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/ocsp", l.local_addr().unwrap().port());
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let answer = answer.clone();
            std::thread::spawn(move || {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                // the head, then the body its Content-Length says
                while let Ok(n) = s.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_ascii_lowercase();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if got.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                std::thread::sleep(delay);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/ocsp-response\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
                let _ = s.write_all(&[head.as_bytes(), &answer].concat());
            });
        }
    });
    (url, asked)
}

/// Authority Information Access (RFC 5280 4.2.2.1) naming one OCSP responder.
fn aia(url: &str) -> Vec<u8> {
    let desc = seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01]), der(0x86, url.as_bytes())]);
    seq(&[der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x01, 0x01]), der(0x04, &seq(&[desc]))])
}

/// Soft does not wait for the responder: the first connection goes on at once, the responder is
/// asked once on the side however many connections come meanwhile, and its answer (revoked)
/// refuses the next ones. Hard waits and refuses the first one already.
#[test]
fn soft_asks_on_the_side_and_hard_waits() {
    let (root_k, leaf_k) = ([1u8; 32], [3u8; 32]);
    let root = Cert::parse(&cert("Phai Root", "Phai Root", &root_k, &root_k, true, &[], FROM, TO)).unwrap();
    let (this, next) = ("20270115000000Z", "20270122000000Z");
    let revoked = der(0xa1, &gt("20270110000000Z"));
    let delay = std::time::Duration::from_millis(300);
    let make = |serial: u8, url: &str| Cert::parse(&cert_x("side.example", "Phai Root", &leaf_k, &root_k, false, &["side.example"], FROM, TO, vec![aia(url)], serial)).unwrap();
    // the answer is about the certificate's serial and issuer, not its URL: made from a twin
    let twin = make(77, "http://127.0.0.1:1/");
    let (url, asked) = responder(ocsp(&twin, &root, revoked.clone(), this, next, &root_k, vec![]), delay);
    let leaf = make(77, &url);

    let start = std::time::Instant::now();
    for _ in 0..50 {
        assert!(revoke::check(&leaf, &root, None, NOW, Revocation::Soft).is_ok());
    }
    assert!(start.elapsed() < delay, "Soft waited for the responder: {:?}", start.elapsed());
    assert!(revoke::settle(std::time::Duration::from_secs(20)));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "one question for fifty connections");
    assert_eq!(revoke::check(&leaf, &root, None, NOW, Revocation::Soft), Err(crate::cert::Problem::Revoked));
    // a stapled answer is read first, as before: it carries the CA's own signature
    let good = ocsp(&leaf, &root, GOOD.to_vec(), this, next, &root_k, vec![]);
    assert!(revoke::check(&leaf, &root, Some(&good), NOW, Revocation::Soft).is_ok());

    // Hard: another certificate, the responder asked there and then
    let twin2 = make(78, "http://127.0.0.1:1/");
    let (url2, asked2) = responder(ocsp(&twin2, &root, revoked, this, next, &root_k, vec![]), std::time::Duration::ZERO);
    let leaf2 = make(78, &url2);
    assert_eq!(revoke::check(&leaf2, &root, None, NOW, Revocation::Hard), Err(crate::cert::Problem::Revoked));
    assert_eq!(asked2.load(std::sync::atomic::Ordering::SeqCst), 1);

    // a responder answering nonsense: Soft lets it through and remembers "nobody answered" for 10
    // minutes (not asked again meanwhile); Hard asks and refuses
    let (url3, asked3) = responder(b"not an OCSP answer".to_vec(), std::time::Duration::ZERO);
    let leaf3 = make(79, &url3);
    assert!(revoke::check(&leaf3, &root, None, NOW, Revocation::Soft).is_ok());
    assert!(revoke::settle(std::time::Duration::from_secs(20)));
    assert!(revoke::check(&leaf3, &root, None, NOW, Revocation::Soft).is_ok());
    assert!(revoke::settle(std::time::Duration::from_secs(20)));
    assert_eq!(asked3.load(std::sync::atomic::Ordering::SeqCst), 1, "asked again within 10 minutes");
    assert!(revoke::check(&leaf3, &root, None, NOW + 601, Revocation::Soft).is_ok());
    assert!(revoke::settle(std::time::Duration::from_secs(20)));
    assert_eq!(asked3.load(std::sync::atomic::Ordering::SeqCst), 2, "asked again after 10 minutes");
    assert_eq!(revoke::check(&leaf3, &root, None, NOW, Revocation::Hard), Err(crate::cert::Problem::RevocationUnknown));
    assert_eq!(asked3.load(std::sync::atomic::Ordering::SeqCst), 3);
}
