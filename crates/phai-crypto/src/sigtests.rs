//! Signatures made by OpenSSL 3.5 on the test VM (testdata/openssl-signatures.txt: an RSA-2048 key
//! with PKCS#1 v1.5 and PSS over SHA-256, P-256 over SHA-256, P-384 over SHA-384), checked by
//! Phai's own code: the reference program says yes, so must we; a changed byte, no.

use crate::ecdsa::{der_signature, Curve};
use crate::rsa::{Hash, PublicKey};
use crate::sha512::sha384;
use crate::Sha256;

fn field(name: &str) -> Vec<u8> {
    let text = include_str!("../testdata/openssl-signatures.txt");
    let v = text.lines().find_map(|l| l.strip_prefix(&format!("{name}="))).unwrap_or_else(|| panic!("{name}"));
    (0..v.len()).step_by(2).map(|i| u8::from_str_radix(&v[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn rsa_pkcs1_and_pss() {
    let key = PublicKey { n: field("rsa_n"), e: vec![1, 0, 1] };
    let msg = field("msg");
    assert_eq!(String::from_utf8(msg.clone()).unwrap(), "ไผ่ signs this");
    let pkcs1 = field("rsa_pkcs1");
    let pss = field("rsa_pss");
    assert!(key.verify_pkcs1(Hash::Sha256, &msg, &pkcs1));
    assert!(key.verify_pss(Hash::Sha256, &msg, &pss));
    assert!(!key.verify_pkcs1(Hash::Sha256, &msg, &pss), "PSS is not PKCS#1 v1.5");
    let mut bad = pkcs1.clone();
    bad[100] ^= 1;
    assert!(!key.verify_pkcs1(Hash::Sha256, &msg, &bad));
    assert!(!key.verify_pss(Hash::Sha256, b"another message", &pss));
}

#[test]
fn ecdsa_p256_and_p384() {
    let msg = field("msg");
    let (r, s) = der_signature(&field("p256_sig")).unwrap();
    let c = Curve::p256();
    assert!(c.verify(&field("p256_pub"), &Sha256::digest(&msg), &r, &s));
    assert!(!c.verify(&field("p256_pub"), &Sha256::digest(b"other"), &r, &s));
    let (r4, s4) = der_signature(&field("p384_sig")).unwrap();
    let c4 = Curve::p384();
    assert!(c4.verify(&field("p384_pub"), &sha384(&msg), &r4, &s4));
    let mut bad = s4.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    assert!(!c4.verify(&field("p384_pub"), &sha384(&msg), &r4, &bad));
}
