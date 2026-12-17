//! phai-crypto against Project Wycheproof's test vectors (C2SP/wycheproof, testvectors_v1, Apache-2.0;
//! the files and their source are in testdata/wycheproof). Each case says valid, invalid or
//! acceptable; phai-crypto must take every valid one with the right answer and refuse every
//! invalid one. Cases its API cannot be asked (a nonce size it does not take) are counted as
//! skipped, with why, in the line each test prints; docs/cert/phai-crypto.md quotes those lines.
//!
//! Run: `cargo test -p phai-crypto --test wycheproof -- --nocapture`

mod common;

use common::{cases, hex, wycheproof, Json, Tally};
use phai_crypto::{aes, chacha, cmac, ecdsa, ed25519, mac, md, rsa, sha512, x25519, Sha256};

// ---------------------------------------------------------------- AEAD

fn aead(file: &str, run: impl Fn(&Json, &Json, &mut Tally)) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (g, c) in cases(&j) {
        run(g, c, &mut t);
    }
    t.check();
}

/// A valid case is taken when sealing gives ct || tag and opening gives the message back; any
/// case is taken by opening when opening gives the message.
fn aead_case(t: &mut Tally, c: &Json, seal: Option<Vec<u8>>, open: Option<Vec<u8>>) {
    let mut sealed = c.hex("ct");
    sealed.extend(c.hex("tag"));
    let msg = c.hex("msg");
    let opened = open.as_deref() == Some(&msg[..]);
    let taken = match c.get("result").str() {
        "valid" => opened && seal.as_deref().is_none_or(|s| s == sealed),
        _ => open.is_some(),
    };
    t.case(c, taken);
}

#[test]
fn aes_gcm() {
    aead("aes_gcm", |g, c, t| {
        if g.get("ivSize").num() != 96 {
            return t.skip(c, "nonce other than 96 bits: gcm_seal/gcm_open take 12 bytes, as TLS 1.3 and SSH use");
        }
        if g.get("tagSize").num() != 128 {
            return t.skip(c, "tag shorter than 128 bits: not made");
        }
        let (key, aad) = (c.hex("key"), c.hex("aad"));
        let nonce: [u8; 12] = c.hex("iv").try_into().unwrap();
        let mut sealed = c.hex("ct");
        sealed.extend(c.hex("tag"));
        let seal = (c.get("result").str() == "valid").then(|| aes::gcm_seal(&key, &nonce, &aad, &c.hex("msg")));
        aead_case(t, c, seal, aes::gcm_open(&key, &nonce, &aad, &sealed));
    });
}

#[test]
fn aes_ccm() {
    aead("aes_ccm", |g, c, t| {
        let tag_len = g.get("tagSize").num() / 8;
        let (key, nonce, aad) = (c.hex("key"), c.hex("iv"), c.hex("aad"));
        let mut sealed = c.hex("ct");
        sealed.extend(c.hex("tag"));
        let sizes_ok = (7..=13).contains(&nonce.len()) && (4..=16).contains(&tag_len) && tag_len % 2 == 0;
        let seal = (c.get("result").str() == "valid" && sizes_ok).then(|| aes::ccm_seal(&key, &nonce, &aad, &c.hex("msg"), tag_len));
        aead_case(t, c, seal, aes::ccm_open(&key, &nonce, &aad, &sealed, tag_len));
    });
}

#[test]
fn chacha20_poly1305() {
    aead("chacha20_poly1305", |_, c, t| {
        let (key, aad) = (c.hex("key"), c.hex("aad"));
        let (Ok(key), Ok(nonce)) = (<[u8; 32]>::try_from(key), <[u8; 12]>::try_from(c.hex("iv"))) else {
            // RFC 8439 2.8: a 256-bit key and a 96-bit nonce; the types do not let any other in.
            return t.case(c, false);
        };
        let mut sealed = c.hex("ct");
        sealed.extend(c.hex("tag"));
        let seal = (c.get("result").str() == "valid").then(|| chacha::seal(&key, &nonce, &aad, &c.hex("msg")));
        aead_case(t, c, seal, chacha::open(&key, &nonce, &aad, &sealed));
    });
}

#[test]
fn xchacha20_poly1305() {
    aead("xchacha20_poly1305", |_, c, t| {
        let (key, aad) = (c.hex("key"), c.hex("aad"));
        let (Ok(key), Ok(nonce)) = (<[u8; 32]>::try_from(key), <[u8; 24]>::try_from(c.hex("iv"))) else {
            return t.case(c, false);
        };
        let mut sealed = c.hex("ct");
        sealed.extend(c.hex("tag"));
        let seal = (c.get("result").str() == "valid").then(|| chacha::xseal(&key, &nonce, &aad, &c.hex("msg")));
        aead_case(t, c, seal, chacha::xopen(&key, &nonce, &aad, &sealed));
    });
}

// ---------------------------------------------------------------- XTS

#[test]
fn aes_xts() {
    let j = wycheproof("aes_xts");
    let mut t = Tally::new("aes_xts");
    for (_, c) in cases(&j) {
        let key = c.hex("key");
        let Some(xts) = aes::Xts::new(&key) else {
            t.skip(c, "AES-192 keys (384-bit XTS key): Xts takes the 256- and 512-bit keys dm-crypt uses");
            continue;
        };
        let msg = c.hex("msg");
        if msg.len() % 16 != 0 {
            t.skip(c, "data unit not whole blocks: no ciphertext stealing, disk sectors are whole blocks");
            continue;
        }
        // Wycheproof's shorter IVs are the tweak's first bytes, the rest zero (as plain64).
        let mut iv = [0u8; 16];
        let v = c.hex("iv");
        iv[..v.len()].copy_from_slice(&v);
        let mut buf = msg.clone();
        xts.encrypt(&iv, &mut buf);
        let enc = buf == c.hex("ct");
        xts.decrypt(&iv, &mut buf);
        t.case(c, enc && buf == msg);
    }
    t.check();
}

// ---------------------------------------------------------------- MACs and HKDF

fn mac_file(file: &str, skip_key: impl Fn(&[u8]) -> Option<&'static str>, f: impl Fn(&[u8], &[u8]) -> Vec<u8>) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (g, c) in cases(&j) {
        let key = c.hex("key");
        if let Some(why) = skip_key(&key) {
            t.skip(c, why);
            continue;
        }
        let want = c.hex("tag");
        let n = g.get("tagSize").num() / 8;
        let got = f(&key, &c.hex("msg"));
        t.case(c, want.len() == n && got.len() >= n && got[..n] == want[..]);
    }
    t.check();
}

#[test]
fn aes_cmac() {
    mac_file(
        "aes_cmac",
        |k| (![16, 24, 32].contains(&k.len())).then_some("a key AES does not have (0, 1, 8, 20, 40 bytes): aes_cmac takes 16/24/32 bytes from its caller"),
        |k, m| cmac::aes_cmac(k, m).to_vec(),
    );
}

#[test]
fn hmac_sha1() {
    mac_file("hmac_sha1", |_| None, |k, m| md::hmac_sha1(k, m).to_vec());
}

#[test]
fn hmac_sha256() {
    mac_file("hmac_sha256", |_| None, |k, m| mac::hmac(mac::Hash::Sha256, k, m));
}

#[test]
fn hmac_sha384() {
    mac_file("hmac_sha384", |_| None, |k, m| mac::hmac(mac::Hash::Sha384, k, m));
}

#[test]
fn hmac_sha512() {
    // both HMACs over SHA-512: mac's (HKDF, TLS) and pbkdf2's (PBKDF2, PKCS #12)
    mac_file("hmac_sha512", |_| None, |k, m| mac::hmac(mac::Hash::Sha512, k, m));
    mac_file("hmac_sha512", |_| None, |k, m| phai_crypto::pbkdf2::hmac(phai_crypto::pbkdf2::Hash::Sha512, k, m));
}

fn hkdf(file: &str, h: mac::Hash) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (_, c) in cases(&j) {
        let size = c.get("size").num();
        // RFC 5869 2.3: L <= 255 * HashLen. hkdf_expand_with cannot say no (it returns a Vec), so the
        // caller asks for at most that; a longer ask is refused here as phai-tls must.
        if size > 255 * h.len() {
            t.case(c, false);
            continue;
        }
        let prk = mac::hkdf_extract_with(h, &c.hex("salt"), &c.hex("ikm"));
        let okm = mac::hkdf_expand_with(h, &prk, &c.hex("info"), size);
        t.case(c, okm == c.hex("okm"));
    }
    t.check();
}

#[test]
fn hkdf_sha256() {
    hkdf("hkdf_sha256", mac::Hash::Sha256);
}

#[test]
fn hkdf_sha384() {
    hkdf("hkdf_sha384", mac::Hash::Sha384);
}

#[test]
fn hkdf_sha512() {
    hkdf("hkdf_sha512", mac::Hash::Sha512);
}

// ---------------------------------------------------------------- key agreement

#[test]
fn x25519() {
    let j = wycheproof("x25519");
    let mut t = Tally::new("x25519");
    for (_, c) in cases(&j) {
        let (Ok(public), Ok(private)) = (<[u8; 32]>::try_from(c.hex("public")), <[u8; 32]>::try_from(c.hex("private"))) else {
            t.case(c, false);
            continue;
        };
        t.case(c, x25519::x25519(&private, &public).to_vec() == c.hex("shared"));
    }
    t.check();
}

/// Wycheproof writes private keys as signed integers: a leading 00 may be there, or bytes missing.
fn fixed(b: &[u8], len: usize) -> Vec<u8> {
    let b = &b[b.iter().position(|&x| x != 0).unwrap_or(b.len())..];
    let mut out = vec![0u8; len.saturating_sub(b.len())];
    out.extend_from_slice(b);
    out
}

fn ecdh(file: &str, curve: ecdsa::Curve, bytes: usize) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (_, c) in cases(&j) {
        let private = fixed(&c.hex("private"), bytes);
        let shared = curve.shared(&private, &c.hex("public"));
        t.case(c, shared.as_deref() == Some(&c.hex("shared")[..]));
    }
    t.check();
}

#[test]
fn ecdh_secp256r1() {
    ecdh("ecdh_secp256r1_ecpoint", ecdsa::Curve::p256(), 32);
}

#[test]
fn ecdh_secp384r1() {
    ecdh("ecdh_secp384r1_ecpoint", ecdsa::Curve::p384(), 48);
}

// ---------------------------------------------------------------- signatures

#[test]
fn ed25519() {
    let j = wycheproof("ed25519");
    let mut t = Tally::new("ed25519");
    for (g, c) in cases(&j) {
        let pk = hex(g.get("publicKey").get("pk").str());
        let (Ok(pk), Ok(sig)) = (<[u8; 32]>::try_from(pk), <[u8; 64]>::try_from(c.hex("sig"))) else {
            t.case(c, false);
            continue;
        };
        t.case(c, ed25519::verify(&pk, &c.hex("msg"), &sig));
    }
    t.check();
}

fn ecdsa_file(file: &str, curve: ecdsa::Curve, bytes: usize, hash: fn(&[u8]) -> Vec<u8>, p1363: bool) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (g, c) in cases(&j) {
        let public = hex(g.get("publicKey").get("uncompressed").str());
        let sig = c.hex("sig");
        let rs = if p1363 {
            (sig.len() == 2 * bytes).then(|| (sig[..bytes].to_vec(), sig[bytes..].to_vec()))
        } else {
            ecdsa::der_signature(&sig)
        };
        let ok = rs.is_some_and(|(r, s)| curve.verify(&public, &hash(&c.hex("msg")), &r, &s));
        t.case(c, ok);
    }
    t.check();
}

fn sha256(m: &[u8]) -> Vec<u8> {
    Sha256::digest(m).to_vec()
}

fn sha384(m: &[u8]) -> Vec<u8> {
    sha512::sha384(m).to_vec()
}

#[test]
fn ecdsa_secp256r1_sha256_der() {
    ecdsa_file("ecdsa_secp256r1_sha256", ecdsa::Curve::p256(), 32, sha256, false);
}

#[test]
fn ecdsa_secp256r1_sha256_p1363() {
    ecdsa_file("ecdsa_secp256r1_sha256_p1363", ecdsa::Curve::p256(), 32, sha256, true);
}

#[test]
fn ecdsa_secp384r1_sha384_der() {
    ecdsa_file("ecdsa_secp384r1_sha384", ecdsa::Curve::p384(), 48, sha384, false);
}

#[test]
fn ecdsa_secp384r1_sha384_p1363() {
    ecdsa_file("ecdsa_secp384r1_sha384_p1363", ecdsa::Curve::p384(), 48, sha384, true);
}

fn rsa_hash(name: &str) -> Option<rsa::Hash> {
    match name {
        "SHA-256" => Some(rsa::Hash::Sha256),
        "SHA-384" => Some(rsa::Hash::Sha384),
        "SHA-512" => Some(rsa::Hash::Sha512),
        _ => None,
    }
}

fn rsa_file(file: &str, pss: bool) {
    let j = wycheproof(file);
    let mut t = Tally::new(file);
    for (g, c) in cases(&j) {
        let k = g.get("publicKey");
        let key = rsa::PublicKey { n: k.hex("modulus"), e: k.hex("publicExponent") };
        let Some(h) = rsa_hash(g.get("sha").str()) else {
            t.skip(c, "a hash rsa does not take (SHA-1, SHA-224, SHA-512/t; TLS signs with none of them)");
            continue;
        };
        if pss {
            let Some(mgf) = rsa_hash(g.get("mgfSha").str()) else {
                t.skip(c, "MGF1 over a hash rsa does not take (SHA-1, SHA-224, SHA-512/t)");
                continue;
            };
            let s_len = g.get("sLen").num();
            if mgf == h && s_len == h.digest(&[]).len() {
                // the common case goes through verify_pss itself as well
                assert_eq!(key.verify_pss(h, &c.hex("msg"), &c.hex("sig")), key.verify_pss_with(h, mgf, s_len, &c.hex("msg"), &c.hex("sig")));
            }
            t.case(c, key.verify_pss_with(h, mgf, s_len, &c.hex("msg"), &c.hex("sig")));
        } else {
            t.case(c, key.verify_pkcs1(h, &c.hex("msg"), &c.hex("sig")));
        }
    }
    t.check();
}

#[test]
fn rsa_pkcs1_2048_sha256() {
    rsa_file("rsa_signature_2048_sha256", false);
}

#[test]
fn rsa_pkcs1_3072_sha384() {
    rsa_file("rsa_signature_3072_sha384", false);
}

#[test]
fn rsa_pkcs1_4096_sha512() {
    rsa_file("rsa_signature_4096_sha512", false);
}

#[test]
fn rsa_pss_2048_sha256() {
    rsa_file("rsa_pss_2048_sha256_mgf1_32", true);
}

#[test]
fn rsa_pss_2048_sha384() {
    rsa_file("rsa_pss_2048_sha384_mgf1_48", true);
}

#[test]
fn rsa_pss_4096_sha512() {
    rsa_file("rsa_pss_4096_sha512_mgf1_64", true);
}

// ---------------------------------------------------------------- what TLS certificates also use (2026-12-17)
// A certificate's signature names its hash apart from its key's curve or size (a P-384 key over
// SHA-256, RSA-8192): phai-tls checks chains with these.

fn sha512(m: &[u8]) -> Vec<u8> {
    sha512::Sha512::digest(m).to_vec()
}

#[test]
fn ecdsa_secp256r1_sha512_der() {
    ecdsa_file("ecdsa_secp256r1_sha512", ecdsa::Curve::p256(), 32, sha512, false);
}

#[test]
fn ecdsa_secp256r1_sha512_p1363() {
    ecdsa_file("ecdsa_secp256r1_sha512_p1363", ecdsa::Curve::p256(), 32, sha512, true);
}

#[test]
fn ecdsa_secp384r1_sha256_der() {
    ecdsa_file("ecdsa_secp384r1_sha256", ecdsa::Curve::p384(), 48, sha256, false);
}

#[test]
fn ecdsa_secp384r1_sha512_der() {
    ecdsa_file("ecdsa_secp384r1_sha512", ecdsa::Curve::p384(), 48, sha512, false);
}

#[test]
fn ecdsa_secp384r1_sha512_p1363() {
    ecdsa_file("ecdsa_secp384r1_sha512_p1363", ecdsa::Curve::p384(), 48, sha512, true);
}

#[test]
fn rsa_pkcs1_every_size_and_hash_tls_uses() {
    for f in [
        "rsa_signature_2048_sha384",
        "rsa_signature_2048_sha512",
        "rsa_signature_3072_sha256",
        "rsa_signature_3072_sha512",
        "rsa_signature_4096_sha256",
        "rsa_signature_4096_sha384",
        "rsa_signature_8192_sha256",
        "rsa_signature_8192_sha384",
        "rsa_signature_8192_sha512",
    ] {
        rsa_file(f, false);
    }
}

#[test]
fn rsa_pss_every_size_and_hash_tls_uses() {
    for f in ["rsa_pss_3072_sha256_mgf1_32", "rsa_pss_4096_sha256_mgf1_32", "rsa_pss_4096_sha384_mgf1_48", "rsa_pss_misc"] {
        rsa_file(f, true);
    }
}

/// The JSON reader itself: escapes, nesting, and that it refuses what is not JSON.
#[test]
fn the_json_reader() {
    let j = Json::parse(r#"{"a":[1,2.5,-3e2],"b":"x\"\\ไ😀","c":{"d":null,"e":true}}"#).unwrap();
    assert_eq!(j.get("a").arr().len(), 3);
    assert_eq!(j.get("b").str(), "x\"\\ไ😀");
    assert!(j.get("c").get("d").is_null());
    for bad in ["", "{", "[1,]", "{\"a\" 1}", "\"open", "[1] 2", &"[".repeat(100)] {
        assert!(Json::parse(bad).is_err(), "{bad:?}");
    }
}
