//! PHP's openssl functions a site signs with (e-Tax's XAdES): `openssl_pkcs12_read`,
//! `openssl_pkey_get_private`, `openssl_sign`, `openssl_verify`, `openssl_x509_parse`,
//! `openssl_error_string`. Written from the specifications, on phai-crypto:
//!
//! - DER (ITU-T X.690) as far as these formats go;
//! - PKCS #12 (RFC 7292): the PFX, its AuthenticatedSafe of data and encryptedData, the SafeBags
//!   (keyBag, pkcs8ShroudedKeyBag, certBag); its MAC (HMAC with the key of B.2's KDF, ID 3, over
//!   the password as a BMPString); PBES2 (RFC 8018 6.2: PBKDF2 with HMAC-SHA-1/256/384/512, then
//!   AES-128/192/256-CBC), what OpenSSL 3 writes; and the older ones of its appendix C (3DES with
//!   two or three keys, RC2 of 40 or 128 bits), what Windows and many CA tools write;
//! - keys: PKCS #8 and PKCS #1 in PEM (RFC 7468) or DER; RSA signatures PKCS #1 v1.5 (RFC 8017).
//!
//! A key is an object of PHP 8's class `OpenSSLAsymmetricKey`, its key held here by the object's
//! id and let go of when the next request begins.

use std::cell::RefCell;
use std::collections::HashMap;

// PKCS #12's hashes, HMAC and PBKDF2: phai-crypto's pbkdf2 module (SHA-1/256/384/512)
use phai_crypto::pbkdf2::{self, Hash as MacHash};
use phai_crypto::rsa::{Hash, PrivateKey, PublicKey};

use super::rt::{self, ClassInfo, R};
use super::{Value, NULL};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

thread_local! {
    /// The keys of this request's OpenSSLAsymmetricKey objects, by object id.
    static KEYS: RefCell<HashMap<u64, Key>> = RefCell::new(HashMap::new());
    /// openssl_error_string()'s queue: the words of what went wrong, oldest first.
    static ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
enum Key {
    Private(PrivateKey),
}

/// A new request: the last one's keys and errors gone.
pub fn reset() {
    KEYS.with(|k| k.borrow_mut().clear());
    ERRORS.with(|e| e.borrow_mut().clear());
}

fn error(msg: &str) {
    ERRORS.with(|e| {
        let mut e = e.borrow_mut();
        // PHP keeps a short queue; a loop that fails forever does not grow it without end
        if e.len() >= 16 {
            e.remove(0);
        }
        e.push(msg.to_string());
    });
}

// ---- DER ---------------------------------------------------------------------------------------

/// One element: its tag, its body and what follows (definite lengths, at most 4 length bytes).
pub fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    if b.len() < 2 {
        return None;
    }
    let tag = b[0];
    let (len, at) = if b[1] < 0x80 {
        (b[1] as usize, 2)
    } else {
        let k = (b[1] & 0x7f) as usize;
        if k == 0 || k > 4 || b.len() < 2 + k {
            return None;
        }
        (b[2..2 + k].iter().fold(0usize, |a, &x| a << 8 | x as usize), 2 + k)
    };
    let end = at.checked_add(len)?;
    (end <= b.len()).then(|| (tag, &b[at..end], &b[end..]))
}

/// One element that must have `tag`: its body and what follows.
pub fn take(b: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (t, body, rest) = tlv(b)?;
    (t == tag).then_some((body, rest))
}

/// Every element in a body.
pub fn items(mut b: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut v = Vec::new();
    while !b.is_empty() {
        let (t, body, rest) = tlv(b)?;
        v.push((t, body));
        b = rest;
    }
    Some(v)
}

/// An OCTET STRING's bytes, primitive (0x04 or an implicit 0x80) or constructed (BER chunks, as
/// some writers give encryptedContent).
fn octets(tag: u8, body: &[u8]) -> Option<Vec<u8>> {
    match tag {
        0x04 | 0x80 => Some(body.to_vec()),
        0x24 | 0xa0 => {
            let mut out = Vec::new();
            for (t, b) in items(body)? {
                out.extend(octets(t, b)?);
            }
            Some(out)
        }
        _ => None,
    }
}

fn small_int(b: &[u8]) -> Option<u32> {
    (b.len() <= 4).then(|| b.iter().fold(0u32, |a, &x| a << 8 | x as u32))
}

const OID_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const OID_ENCRYPTED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x06];
const OID_KEY_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x01];
const OID_SHROUDED_KEY_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x02];
const OID_CERT_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x03];
const OID_X509_CERT: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x16, 0x01];
/// pkcs-12PbeIds (RFC 7292 appendix C), the last number saying which.
const OID_PKCS12_PBE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01];
const OID_PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const OID_PBKDF2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0c];
const OID_SHA1: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

/// The HMAC hash a PRF or digest OID names (hmacWithSHA* of RFC 8018 B.1.2, or the hash itself).
fn mac_hash(oid: &[u8]) -> Option<MacHash> {
    const HMAC: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02];
    match oid {
        OID_SHA1 => Some(MacHash::Sha1),
        OID_SHA256 => Some(MacHash::Sha256),
        OID_SHA384 => Some(MacHash::Sha384),
        OID_SHA512 => Some(MacHash::Sha512),
        o if o.len() == 8 && o.starts_with(HMAC) => match o[7] {
            7 => Some(MacHash::Sha1),
            9 => Some(MacHash::Sha256),
            10 => Some(MacHash::Sha384),
            11 => Some(MacHash::Sha512),
            _ => None,
        },
        _ => None,
    }
}

// ---- PKCS #12 ----------------------------------------------------------------------------------

/// Why a PKCS #12 file was not read.
#[derive(Debug, PartialEq)]
pub enum P12Error {
    /// Not a PFX as RFC 7292 writes it.
    Bad,
    /// The MAC does not match: a wrong password (or a changed file).
    Password,
    /// Encrypted in a way not read here yet (its OID's last numbers said).
    Cipher(String),
}

/// What a PKCS #12 file holds: the private key (PKCS #8 DER) and the certificates (DER), the
/// first the key's own.
pub struct P12 {
    pub key: Option<Vec<u8>>,
    pub certs: Vec<Vec<u8>>,
}

/// RFC 7292 B.2's key derivation (`id` 1 key, 2 IV, 3 MAC key) with hash `h`; the password as
/// B.1 asks: a BMPString (UTF-16 big-endian) with two zero bytes after it.
pub fn p12_kdf(h: MacHash, id: u8, password: &str, salt: &[u8], iterations: u32, n: usize) -> Option<Vec<u8>> {
    if iterations == 0 || iterations > pbkdf2::MAX_ITERATIONS {
        return None;
    }
    let (u, v) = (h.len(), h.block_len());
    let mut pw: Vec<u8> = password.encode_utf16().flat_map(|c| c.to_be_bytes()).collect();
    pw.extend_from_slice(&[0, 0]);
    let fill = |x: &[u8]| -> Vec<u8> { if x.is_empty() { Vec::new() } else { (0..v * x.len().div_ceil(v)).map(|i| x[i % x.len()]).collect() } };
    let mut i_block = fill(salt);
    i_block.extend(fill(&pw));
    let d = vec![id; v];
    let mut out = Vec::new();
    while out.len() < n {
        let mut a = h.digest(&[d.as_slice(), &i_block]);
        for _ in 1..iterations {
            a = h.digest(&[&a]);
        }
        let b: Vec<u8> = (0..v).map(|k| a[k % u]).collect();
        for chunk in i_block.chunks_mut(v) {
            // I_j = (I_j + B + 1) mod 2^(8v)
            let mut carry = 1u16;
            for k in (0..v).rev() {
                let s = chunk[k] as u16 + b[k] as u16 + carry;
                chunk[k] = s as u8;
                carry = s >> 8;
            }
        }
        out.extend_from_slice(&a[..u.min(n - out.len())]);
    }
    phai_crypto::zeroize(&mut pw);
    Some(out)
}

/// An AlgorithmIdentifier's body: its OID and parameters.
fn alg(body: &[u8]) -> Option<(&[u8], &[u8])> {
    let (oid, params) = take(body, 0x06)?;
    Some((oid, params))
}

/// Encrypted bytes made plain with the algorithm `algorithm` (an AlgorithmIdentifier's body).
fn decrypt(algorithm: &[u8], password: &str, data: &[u8]) -> Result<Vec<u8>, P12Error> {
    let (oid, params) = alg(algorithm).ok_or(P12Error::Bad)?;
    // RFC 7292 appendix C's own schemes: key and IV from B.2's KDF with SHA-1;
    // 1.2.840.113549.1.12.1.{3: 3-key 3DES, 4: 2-key 3DES, 5: 128-bit RC2, 6: 40-bit RC2}
    if oid.len() == 10 && oid.starts_with(OID_PKCS12_PBE) && (3..=6).contains(&oid[9]) {
        let (p, _) = take(params, 0x30).ok_or(P12Error::Bad)?;
        let (salt, r) = take(p, 0x04).ok_or(P12Error::Bad)?;
        let (iter, _) = take(r, 0x02).ok_or(P12Error::Bad)?;
        let iterations = small_int(iter).ok_or(P12Error::Bad)?;
        let key_len = match oid[9] {
            3 => 24,
            4 | 5 => 16,
            _ => 5,
        };
        let mut key = p12_kdf(MacHash::Sha1, 1, password, salt, iterations, key_len).ok_or(P12Error::Bad)?;
        let iv = p12_kdf(MacHash::Sha1, 2, password, salt, iterations, 8).ok_or(P12Error::Bad)?;
        let iv: [u8; 8] = iv.try_into().map_err(|_| P12Error::Bad)?;
        let plain = match oid[9] {
            3 => phai_crypto::des::tdes_cbc_decrypt(&key, &iv, data),
            4 => {
                // two keys: K1 K2 K1
                let mut k3 = [key.as_slice(), &key[..8]].concat();
                let p = phai_crypto::des::tdes_cbc_decrypt(&k3, &iv, data);
                phai_crypto::zeroize(&mut k3);
                p
            }
            5 => phai_crypto::rc2::rc2_cbc_decrypt(&key, 128, &iv, data),
            _ => phai_crypto::rc2::rc2_cbc_decrypt(&key, 40, &iv, data),
        };
        phai_crypto::zeroize(&mut key);
        return plain.ok_or(P12Error::Password);
    }
    if oid != OID_PBES2 {
        let last: Vec<String> = oid.iter().rev().take(2).rev().map(|b| b.to_string()).collect();
        return Err(P12Error::Cipher(format!("1.2.840.113549.1.12.1.{}", last.last().cloned().unwrap_or_default())));
    }
    let (p, _) = take(params, 0x30).ok_or(P12Error::Bad)?;
    let (kdf, r) = take(p, 0x30).ok_or(P12Error::Bad)?;
    let (enc, _) = take(r, 0x30).ok_or(P12Error::Bad)?;
    let (kdf_oid, kdf_params) = alg(kdf).ok_or(P12Error::Bad)?;
    if kdf_oid != OID_PBKDF2 {
        return Err(P12Error::Cipher("a KDF other than PBKDF2".into()));
    }
    let (kp, _) = take(kdf_params, 0x30).ok_or(P12Error::Bad)?;
    let (salt, r) = take(kp, 0x04).ok_or(P12Error::Bad)?;
    let (iter, mut r) = take(r, 0x02).ok_or(P12Error::Bad)?;
    let iterations = small_int(iter).ok_or(P12Error::Bad)?;
    let mut prf = MacHash::Sha1;
    while !r.is_empty() {
        let (t, body, rest) = tlv(r).ok_or(P12Error::Bad)?;
        if t == 0x30 {
            prf = mac_hash(alg(body).ok_or(P12Error::Bad)?.0).ok_or(P12Error::Cipher("its PBKDF2 PRF".into()))?;
        }
        r = rest;
    }
    let (enc_oid, enc_params) = alg(enc).ok_or(P12Error::Bad)?;
    // aes-128/192/256-CBC: 2.16.840.1.101.3.4.1.{2,22,42}
    const AES: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01];
    let key_len = match enc_oid {
        o if o.len() == 9 && o.starts_with(AES) && o[8] == 2 => 16,
        o if o.len() == 9 && o.starts_with(AES) && o[8] == 22 => 24,
        o if o.len() == 9 && o.starts_with(AES) && o[8] == 42 => 32,
        _ => return Err(P12Error::Cipher("a PBES2 cipher other than AES-CBC".into())),
    };
    let (iv, _) = take(enc_params, 0x04).ok_or(P12Error::Bad)?;
    let iv: [u8; 16] = iv.try_into().map_err(|_| P12Error::Bad)?;
    // a file asking for none, or for hours of work, is refused before PBKDF2 runs
    if iterations == 0 || iterations > pbkdf2::MAX_ITERATIONS {
        return Err(P12Error::Bad);
    }
    let mut key = vec![0u8; key_len];
    pbkdf2::pbkdf2(prf, password.as_bytes(), salt, iterations, &mut key);
    let plain = phai_crypto::aes::cbc_decrypt(&key, &iv, data);
    phai_crypto::zeroize(&mut key);
    plain.ok_or(P12Error::Password)
}

/// The SafeBags of one SafeContents: keys and certificates into `out`.
fn bags(safe: &[u8], password: &str, out: &mut P12) -> Result<(), P12Error> {
    let (seq, _) = take(safe, 0x30).ok_or(P12Error::Bad)?;
    for (t, bag) in items(seq).ok_or(P12Error::Bad)? {
        if t != 0x30 {
            return Err(P12Error::Bad);
        }
        let (id, r) = take(bag, 0x06).ok_or(P12Error::Bad)?;
        let (value, _) = take(r, 0xa0).ok_or(P12Error::Bad)?;
        match id {
            OID_KEY_BAG => out.key = Some(value.to_vec()),
            OID_SHROUDED_KEY_BAG => {
                let (epki, _) = take(value, 0x30).ok_or(P12Error::Bad)?;
                let (algorithm, r) = take(epki, 0x30).ok_or(P12Error::Bad)?;
                let (data, _) = take(r, 0x04).ok_or(P12Error::Bad)?;
                out.key = Some(decrypt(algorithm, password, data)?);
            }
            OID_CERT_BAG => {
                let (cb, _) = take(value, 0x30).ok_or(P12Error::Bad)?;
                let (cid, r) = take(cb, 0x06).ok_or(P12Error::Bad)?;
                if cid == OID_X509_CERT {
                    let (inner, _) = take(r, 0xa0).ok_or(P12Error::Bad)?;
                    let (der, _) = take(inner, 0x04).ok_or(P12Error::Bad)?;
                    out.certs.push(der.to_vec());
                }
            }
            // CRL bags, secret bags, nested SafeContents: not what a signer needs
            _ => {}
        }
    }
    Ok(())
}

/// A PKCS #12 file read with `password`: its MAC checked first (RFC 7292 5.1), then each part.
pub fn read_p12(b: &[u8], password: &str) -> Result<P12, P12Error> {
    let (pfx, _) = take(b, 0x30).ok_or(P12Error::Bad)?;
    let (_version, r) = take(pfx, 0x02).ok_or(P12Error::Bad)?;
    let (auth_safe, r) = take(r, 0x30).ok_or(P12Error::Bad)?;
    let (ct, r2) = take(auth_safe, 0x06).ok_or(P12Error::Bad)?;
    if ct != OID_DATA {
        return Err(P12Error::Cipher("a public-key protected PFX".into()));
    }
    let (wrapped, _) = take(r2, 0xa0).ok_or(P12Error::Bad)?;
    let (t, body, _) = tlv(wrapped).ok_or(P12Error::Bad)?;
    let content = octets(t, body).ok_or(P12Error::Bad)?;
    if !r.is_empty() {
        let (mac_data, _) = take(r, 0x30).ok_or(P12Error::Bad)?;
        let (digest_info, r) = take(mac_data, 0x30).ok_or(P12Error::Bad)?;
        let (algorithm, r3) = take(digest_info, 0x30).ok_or(P12Error::Bad)?;
        let (want, _) = take(r3, 0x04).ok_or(P12Error::Bad)?;
        let (salt, r) = take(r, 0x04).ok_or(P12Error::Bad)?;
        let iterations = match take(r, 0x02) {
            Some((i, _)) => small_int(i).ok_or(P12Error::Bad)?,
            None => 1,
        };
        let h = mac_hash(alg(algorithm).ok_or(P12Error::Bad)?.0).ok_or(P12Error::Cipher("its MAC's hash".into()))?;
        let mut key = p12_kdf(h, 3, password, salt, iterations, h.len()).ok_or(P12Error::Bad)?;
        let got = pbkdf2::hmac(h, &key, &content);
        phai_crypto::zeroize(&mut key);
        if got.len() != want.len() || got.iter().zip(want).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
            return Err(P12Error::Password);
        }
    }
    let mut out = P12 { key: None, certs: Vec::new() };
    let (seq, _) = take(&content, 0x30).ok_or(P12Error::Bad)?;
    for (t, ci) in items(seq).ok_or(P12Error::Bad)? {
        if t != 0x30 {
            return Err(P12Error::Bad);
        }
        let (oid, r) = take(ci, 0x06).ok_or(P12Error::Bad)?;
        let (inner, _) = take(r, 0xa0).ok_or(P12Error::Bad)?;
        if oid == OID_DATA {
            let (t, body, _) = tlv(inner).ok_or(P12Error::Bad)?;
            bags(&octets(t, body).ok_or(P12Error::Bad)?, password, &mut out)?;
        } else if oid == OID_ENCRYPTED_DATA {
            let (ed, _) = take(inner, 0x30).ok_or(P12Error::Bad)?;
            let (_v, r) = take(ed, 0x02).ok_or(P12Error::Bad)?;
            let (eci, _) = take(r, 0x30).ok_or(P12Error::Bad)?;
            let (_ct, r) = take(eci, 0x06).ok_or(P12Error::Bad)?;
            let (algorithm, r) = take(r, 0x30).ok_or(P12Error::Bad)?;
            let (t, body, _) = tlv(r).ok_or(P12Error::Bad)?;
            let data = octets(t, body).ok_or(P12Error::Bad)?;
            bags(&decrypt(algorithm, password, &data)?, password, &mut out)?;
        }
    }
    Ok(out)
}

// ---- PEM ---------------------------------------------------------------------------------------

/// DER as PEM (RFC 7468): base64 in lines of 64, as OpenSSL writes it.
pub fn pem(label: &str, der: &[u8]) -> String {
    let b = super::text::base64(der);
    let mut s = format!("-----BEGIN {label}-----\n");
    for line in b.as_bytes().chunks(64) {
        s.push_str(&String::from_utf8_lossy(line));
        s.push('\n');
    }
    s.push_str(&format!("-----END {label}-----\n"));
    s
}

/// The first PEM block's label and DER, or (None, the bytes) when they are not PEM.
fn unpem(b: &[u8]) -> Option<(String, Vec<u8>)> {
    let t = std::str::from_utf8(b).ok()?;
    let start = t.find("-----BEGIN ")?;
    let rest = &t[start + 11..];
    let label_end = rest.find("-----")?;
    let label = rest[..label_end].to_string();
    let body_start = label_end + 5;
    let end = rest.find(&format!("-----END {label}-----"))?;
    let body: String = rest[body_start..end].chars().filter(|c| !c.is_whitespace()).collect();
    match super::text::base64_decode(&[Value::from(body), Value::Bool(true)]) {
        Value::Bool(false) => None,
        v => Some((label, v.bytes().into_owned())),
    }
}

// ---- the functions -----------------------------------------------------------------------------

/// `openssl_pkcs12_read($pkcs12, &$certificates, $passphrase)`: true and ['cert' => PEM,
/// 'pkey' => PEM, 'extracerts' => [...] when there are more], or false.
pub fn openssl_pkcs12_read(a: &mut [Value]) -> R {
    let b = arg(a, 0).bytes().into_owned();
    let pass = arg(a, 2).string();
    match read_p12(&b, &pass) {
        Ok(p) => {
            let mut out = super::Array::new();
            if let Some(c) = p.certs.first() {
                out.set(super::Key::from("cert"), Value::from(pem("CERTIFICATE", c)));
            }
            if let Some(k) = &p.key {
                out.set(super::Key::from("pkey"), Value::from(pem("PRIVATE KEY", k)));
            }
            if p.certs.len() > 1 {
                let extra: Vec<Value> = p.certs[1..].iter().map(|c| Value::from(pem("CERTIFICATE", c))).collect();
                out.set(super::Key::from("extracerts"), Value::from(super::Array::from_values(extra)));
            }
            if let Some(slot) = a.get_mut(1) {
                *slot = Value::from(out);
            }
            Ok(Value::Bool(true))
        }
        Err(e) => {
            error(&match e {
                P12Error::Bad => "error:0A000000:PKCS12 routines::decode error".to_string(),
                P12Error::Password => "error:11800071:PKCS12 routines::mac verify failure".to_string(),
                P12Error::Cipher(c) => format!("error:0308010C:digital envelope routines::unsupported ({c}: phs reads PBES2 with AES, 3DES and RC2)"),
            });
            Ok(Value::Bool(false))
        }
    }
}

fn key_object(k: Key) -> R {
    let o = rt::new("OpenSSLAsymmetricKey", &mut [])?;
    if let Value::Obj(obj) = &o {
        KEYS.with(|m| m.borrow_mut().insert(obj.id, k));
    }
    Ok(o)
}

fn key_of(v: &Value) -> Option<Key> {
    if let Value::Obj(o) = v {
        return KEYS.with(|m| m.borrow().get(&o.id).cloned());
    }
    None
}

/// A private key from PEM or DER (PKCS #8 or PKCS #1).
fn private_from(b: &[u8]) -> Option<PrivateKey> {
    match unpem(b) {
        Some((label, der)) if label == "PRIVATE KEY" => PrivateKey::from_pkcs8(&der),
        Some((label, der)) if label == "RSA PRIVATE KEY" => PrivateKey::from_der(&der),
        Some(_) => None,
        None => PrivateKey::from_pkcs8(b).or_else(|| PrivateKey::from_der(b)),
    }
}

/// `openssl_pkey_get_private($key, $passphrase = null)`: an OpenSSLAsymmetricKey, or false.
pub fn openssl_pkey_get_private(a: &mut [Value]) -> R {
    let v = arg(a, 0);
    if let Some(Key::Private(k)) = key_of(&v) {
        return key_object(Key::Private(k));
    }
    match private_from(&v.bytes()) {
        Some(k) => key_object(Key::Private(k)),
        None => {
            error("error:1E08010C:DECODER routines::unsupported");
            Ok(Value::Bool(false))
        }
    }
}

/// The public key of a certificate (SubjectPublicKeyInfo of rsaEncryption).
fn cert_public(der: &[u8]) -> Option<PublicKey> {
    let (cert, _) = take(der, 0x30)?;
    let (tbs, _) = take(cert, 0x30)?;
    let mut r = tbs;
    // [0] version, serial, signature, issuer, validity, subject, then the key
    if r.first() == Some(&0xa0) {
        r = tlv(r)?.2;
    }
    for _ in 0..5 {
        r = tlv(r)?.2;
    }
    let (spki, _) = take(r, 0x30)?;
    let (_alg, r) = take(spki, 0x30)?;
    let (bits, _) = take(r, 0x03)?;
    let (rsa, _) = take(bits.get(1..)?, 0x30)?;
    let (n, r) = take(rsa, 0x02)?;
    let (e, _) = take(r, 0x02)?;
    let strip = |x: &[u8]| x[x.iter().position(|&b| b != 0).unwrap_or(x.len())..].to_vec();
    Some(PublicKey { n: strip(n), e: strip(e) })
}

fn public_from(v: &Value) -> Option<PublicKey> {
    match key_of(v) {
        Some(Key::Private(k)) => return Some(k.public()),
        None => {}
    }
    let b = v.bytes();
    match unpem(&b) {
        Some((label, der)) if label == "CERTIFICATE" => cert_public(&der),
        Some((label, der)) if label == "PRIVATE KEY" => PrivateKey::from_pkcs8(&der).map(|k| k.public()),
        _ => None,
    }
}

fn algo(a: &[Value], i: usize) -> Option<Hash> {
    match a.get(i).map(|v| v.int()).unwrap_or(1) {
        7 => Some(Hash::Sha256),
        8 => Some(Hash::Sha384),
        9 => Some(Hash::Sha512),
        _ => None,
    }
}

/// `openssl_sign($data, &$signature, $private_key, $algorithm = OPENSSL_ALGO_SHA1)`: RSA PKCS #1
/// v1.5 with SHA-256, -384 or -512 (SHA-1 and others: false, with a word saying so).
pub fn openssl_sign(a: &mut [Value]) -> R {
    let data = arg(a, 0).bytes().into_owned();
    let key = match key_of(&arg(a, 2)) {
        Some(Key::Private(k)) => Some(k),
        _ => private_from(&arg(a, 2).bytes()),
    };
    let (Some(key), Some(h)) = (key, algo(a, 3)) else {
        error("error:phs:openssl_sign: an RSA private key and OPENSSL_ALGO_SHA256, SHA384 or SHA512");
        return Ok(Value::Bool(false));
    };
    let mut rand = |buf: &mut [u8]| crate::secure::random(buf);
    match key.sign_pkcs1(h, &data, &mut rand) {
        Some(sig) => {
            if let Some(slot) = a.get_mut(1) {
                *slot = Value::from_bytes(sig);
            }
            Ok(Value::Bool(true))
        }
        None => {
            error("error:phs:openssl_sign: the key cannot sign this");
            Ok(Value::Bool(false))
        }
    }
}

/// `openssl_verify($data, $signature, $public_key, $algorithm)`: 1, 0, or -1 (an error).
pub fn openssl_verify(a: &mut [Value]) -> R {
    let (Some(key), Some(h)) = (public_from(&arg(a, 2)), algo(a, 3)) else {
        error("error:phs:openssl_verify: an RSA key or certificate and OPENSSL_ALGO_SHA256, SHA384 or SHA512");
        return Ok(Value::Int(-1));
    };
    Ok(Value::Int(key.verify_pkcs1(h, &arg(a, 0).bytes(), &arg(a, 1).bytes()) as i64))
}

/// `openssl_error_string()`: the oldest word still waiting, or false.
pub fn openssl_error_string(_: &mut [Value]) -> R {
    Ok(ERRORS.with(|e| {
        let mut e = e.borrow_mut();
        if e.is_empty() { Value::Bool(false) } else { Value::from(e.remove(0)) }
    }))
}

// ---- X.509 -------------------------------------------------------------------------------------

/// An attribute type's short name as OpenSSL gives it (X.520, PKCS #9), or its dotted OID.
fn attr_name(oid: &[u8]) -> String {
    match oid {
        [0x55, 0x04, n] => match n {
            3 => "CN",
            4 => "SN",
            5 => "serialNumber",
            6 => "C",
            7 => "L",
            8 => "ST",
            9 => "street",
            10 => "O",
            11 => "OU",
            12 => "title",
            42 => "GN",
            97 => "organizationIdentifier",
            _ => return dotted(oid),
        }
        .to_string(),
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x01] => "emailAddress".to_string(),
        [0x09, 0x92, 0x26, 0x89, 0x93, 0xf2, 0x2c, 0x64, 0x01, 0x19] => "DC".to_string(),
        [0x09, 0x92, 0x26, 0x89, 0x93, 0xf2, 0x2c, 0x64, 0x01, 0x01] => "UID".to_string(),
        _ => dotted(oid),
    }
}

/// An OID in dotted form (X.690 8.19).
fn dotted(oid: &[u8]) -> String {
    let mut parts = Vec::new();
    let mut v: u64 = 0;
    for (i, &b) in oid.iter().enumerate() {
        v = v << 7 | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            if parts.is_empty() {
                let first = (v / 40).min(2);
                parts.push(first.to_string());
                parts.push((v - 40 * first).to_string());
            } else {
                parts.push(v.to_string());
            }
            v = 0;
        }
        let _ = i;
    }
    parts.join(".")
}

/// A string attribute's text: UTF8String, PrintableString, IA5String, T61String (as Latin-1),
/// BMPString (UTF-16BE), UniversalString (UTF-32BE).
fn der_text(tag: u8, b: &[u8]) -> String {
    match tag {
        0x1e => String::from_utf16_lossy(&b.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>()),
        0x1c => b.chunks(4).filter_map(|c| (c.len() == 4).then(|| char::from_u32(u32::from_be_bytes([c[0], c[1], c[2], c[3]]))).flatten()).collect(),
        0x14 => b.iter().map(|&x| x as char).collect(),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// A Name as PHP gives it: the array (a key seen twice holds a list) and the one-line form
/// (`/C=TH/O=...`, bytes past ASCII written `\xE0`, as OpenSSL's X509_NAME_oneline).
fn name(b: &[u8]) -> Option<(super::Array, String)> {
    let mut arr = super::Array::new();
    let mut line = String::new();
    for (t, rdn) in items(b)? {
        if t != 0x31 {
            return None;
        }
        for (t, atv) in items(rdn)? {
            if t != 0x30 {
                return None;
            }
            let (oid, r) = take(atv, 0x06)?;
            let (st, val, _) = tlv(r)?;
            let k = attr_name(oid);
            let text = der_text(st, val);
            line.push('/');
            line.push_str(&k);
            line.push('=');
            for &x in text.as_bytes() {
                if x.is_ascii() && x >= 0x20 && x != 0x7f {
                    line.push(x as char);
                } else {
                    line.push_str(&format!("\\x{x:02X}"));
                }
            }
            let key = super::Key::from(k.as_str());
            match arr.get(&key) {
                None => arr.set(key, Value::from(text)),
                Some(Value::Array(list)) => {
                    let mut list = (**list).clone();
                    list.push(Value::from(text));
                    arr.set(key, Value::from(list));
                }
                Some(first) => {
                    let list = super::Array::from_values([first.clone(), Value::from(text)]);
                    arr.set(key, Value::from(list));
                }
            }
        }
    }
    Some((arr, line))
}

/// UTCTime (YYMMDDHHMMSSZ, 50-99 meaning 19xx: RFC 5280 4.1.2.5.1) or GeneralizedTime as seconds
/// since 1970.
fn der_time(tag: u8, b: &[u8]) -> Option<i64> {
    let t = std::str::from_utf8(b).ok()?;
    let t = t.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if t.len() == 12 => {
            let y: i64 = t[..2].parse().ok()?;
            (if y >= 50 { 1900 + y } else { 2000 + y }, &t[2..])
        }
        0x18 if t.len() >= 14 => (t[..4].parse().ok()?, &t[4..14]),
        _ => return None,
    };
    let n = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let days = super::f::days_from_civil(year, n(0)?, n(2)?);
    Some(days * 86400 + n(4)? * 3600 + n(6)? * 60 + n(8)?)
}

/// An unsigned big-endian integer in decimal.
fn decimal(b: &[u8]) -> String {
    let mut digits = b.to_vec();
    let mut out = Vec::new();
    while digits.iter().any(|&x| x != 0) {
        let mut rem = 0u32;
        for d in digits.iter_mut() {
            let cur = rem << 8 | *d as u32;
            *d = (cur / 10) as u8;
            rem = cur % 10;
        }
        out.push(b'0' + rem as u8);
    }
    if out.is_empty() {
        out.push(b'0');
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The signature algorithm's short name, long name and OpenSSL's NID, for the RSA ones.
fn sig_names(oid: &[u8]) -> Option<(&'static str, &'static str, i64)> {
    const PKCS1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01];
    if oid.len() != 9 || !oid.starts_with(PKCS1) {
        return None;
    }
    Some(match oid[8] {
        5 => ("RSA-SHA1", "sha1WithRSAEncryption", 65),
        11 => ("RSA-SHA256", "sha256WithRSAEncryption", 668),
        12 => ("RSA-SHA384", "sha384WithRSAEncryption", 669),
        13 => ("RSA-SHA512", "sha512WithRSAEncryption", 670),
        14 => ("RSA-SHA224", "sha224WithRSAEncryption", 671),
        _ => return None,
    })
}

/// A certificate as openssl_x509_parse gives it, without `hash`, `purposes` and the
/// extensions' decoded values (each extension is there by name with its DER as hex).
fn x509_parse(der: &[u8]) -> Option<super::Array> {
    let (cert, _) = take(der, 0x30)?;
    let (tbs, r) = take(cert, 0x30)?;
    let (sig_alg, _) = take(r, 0x30)?;
    let mut r = tbs;
    let mut version = 0i64;
    if r.first() == Some(&0xa0) {
        let (v, rest) = take(r, 0xa0)?;
        version = small_int(take(v, 0x02)?.0)? as i64;
        r = rest;
    }
    let (serial, r) = take(r, 0x02)?;
    let (_sig, r) = take(r, 0x30)?;
    let (issuer, r) = take(r, 0x30)?;
    let (validity, r) = take(r, 0x30)?;
    let (subject, r) = take(r, 0x30)?;
    let (_spki, mut r) = take(r, 0x30)?;
    let (from_tag, from, vr) = tlv(validity)?;
    let (to_tag, to, _) = tlv(vr)?;
    let (subj, line) = name(subject)?;
    let (iss, _) = name(issuer)?;
    let mut out = super::Array::new();
    let set = |out: &mut super::Array, k: &str, v: Value| out.set(super::Key::from(k), v);
    set(&mut out, "name", Value::from(line));
    set(&mut out, "subject", Value::from(subj));
    set(&mut out, "issuer", Value::from(iss));
    set(&mut out, "version", Value::Int(version));
    let serial_bytes = &serial[serial.iter().position(|&b| b != 0).unwrap_or(serial.len().saturating_sub(1))..];
    set(&mut out, "serialNumber", Value::from(decimal(serial_bytes)));
    set(&mut out, "serialNumberHex", Value::from(serial.iter().map(|x| format!("{x:02X}")).collect::<String>()));
    set(&mut out, "validFrom", Value::from(String::from_utf8_lossy(from).into_owned()));
    set(&mut out, "validTo", Value::from(String::from_utf8_lossy(to).into_owned()));
    set(&mut out, "validFrom_time_t", Value::Int(der_time(from_tag, from)?));
    set(&mut out, "validTo_time_t", Value::Int(der_time(to_tag, to)?));
    if let Some((sn, ln, nid)) = sig_names(alg(sig_alg)?.0) {
        set(&mut out, "signatureTypeSN", Value::from(sn));
        set(&mut out, "signatureTypeLN", Value::from(ln));
        set(&mut out, "signatureTypeNID", Value::Int(nid));
    }
    let mut ext = super::Array::new();
    while !r.is_empty() {
        let (t, body, rest) = tlv(r)?;
        if t == 0xa3 {
            let (list, _) = take(body, 0x30)?;
            for (_, e) in items(list)? {
                let (oid, er) = take(e, 0x06)?;
                let (mut t2, mut v, mut er2) = tlv(er)?;
                if t2 == 0x01 {
                    (t2, v, er2) = tlv(er2)?;
                }
                let _ = (t2, er2);
                ext.set(super::Key::from(dotted(oid).as_str()), Value::from(v.iter().map(|x| format!("{x:02x}")).collect::<String>()));
            }
        }
        r = rest;
    }
    set(&mut out, "extensions", Value::from(ext));
    Some(out)
}

/// `openssl_x509_parse($certificate)`: the certificate's fields (PEM or DER), or false.
pub fn openssl_x509_parse(a: &mut [Value]) -> R {
    let b = arg(a, 0).bytes().into_owned();
    let der = match unpem(&b) {
        Some((l, der)) if l == "CERTIFICATE" || l == "X509 CERTIFICATE" => der,
        Some(_) => return Ok(Value::Bool(false)),
        None => b,
    };
    Ok(match x509_parse(&der) {
        Some(arr) => Value::from(arr),
        None => {
            error("error:0680007B:asn1 encoding routines::header too long");
            Value::Bool(false)
        }
    })
}

fn no_consts(_: &str) -> Option<R> {
    None
}

pub static CLASSES: &[ClassInfo] = &[ClassInfo { name: "OpenSSLAsymmetricKey", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] }];

#[cfg(test)]
mod tests {
    use super::*;

    const P12: &[u8] = include_bytes!("../../tests/data/test.p12");

    fn php_json(name: &str) -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap()
    }

    /// The file PHP 8.2's openssl wrote: read with its password to the same PEM PHP gave; a
    /// wrong password is refused by the MAC; a cut file is refused, never a panic.
    #[test]
    fn reads_what_openssl_wrote() {
        let p = read_p12(P12, "p12-pass").expect("read");
        let want = php_json("test-p12-read.json");
        let cert = pem("CERTIFICATE", &p.certs[0]);
        let key = pem("PRIVATE KEY", p.key.as_ref().unwrap());
        let esc = |s: &str| s.replace('\n', "\\n");
        assert!(want.contains(&esc(&cert)), "the certificate as PHP gave it");
        assert!(want.contains(&esc(&key)), "the key as PHP gave it");
        assert_eq!(read_p12(P12, "wrong").err(), Some(P12Error::Password));
        // the same key and certificate as OpenSSL writes them for old tools (3DES, MAC SHA-1)
        let old = read_p12(include_bytes!("../../tests/data/test-3des.p12"), "p12-pass").expect("3DES");
        assert_eq!(old.key, p.key);
        assert_eq!(old.certs, p.certs);
        assert_eq!(read_p12(include_bytes!("../../tests/data/test-3des.p12"), "wrong").err(), Some(P12Error::Password));
        // Windows' way (OpenSSL -legacy): certificates under 40-bit RC2, the key under 3DES
        let win = read_p12(include_bytes!("../../tests/data/test-legacy.p12"), "p12-pass").expect("RC2-40");
        assert_eq!((win.key, win.certs), (p.key.clone(), p.certs.clone()));
        for n in [0, 1, 10, 100, P12.len() / 2, P12.len() - 1] {
            assert!(read_p12(&P12[..n], "p12-pass").is_err(), "cut at {n}");
        }
        // signs as PHP signed with that key
        let k = PrivateKey::from_pkcs8(p.key.as_ref().unwrap()).unwrap();
        let mut rand = |b: &mut [u8]| b.fill(7);
        let sig = k.sign_pkcs1(Hash::Sha512, "<x>ไผ่</x>".as_bytes(), &mut rand).unwrap();
        let hex: String = sig.iter().map(|x| format!("{x:02x}")).collect();
        assert_eq!(hex, php_json("test-sign-sha512.hex").trim());
        assert!(cert_public(&p.certs[0]).unwrap().verify_pkcs1(Hash::Sha512, "<x>ไผ่</x>".as_bytes(), &sig));
    }

    /// openssl_x509_parse's fields for that certificate, each as PHP 8.2 gave it.
    #[test]
    fn parses_as_php() {
        let p = read_p12(P12, "p12-pass").unwrap();
        let got = x509_parse(&p.certs[0]).unwrap();
        let want = php_json("test-x509-parse.json");
        let field = |k: &str| -> String {
            let at = want.find(&format!("\"{k}\": ")).unwrap() + k.len() + 4;
            let rest = &want[at..];
            rest[..rest.find(",\n").unwrap()].trim_matches('"').replace("\\\\", "\\")
        };
        for k in ["name", "serialNumber", "serialNumberHex", "validFrom", "validTo", "signatureTypeSN", "signatureTypeLN"] {
            assert_eq!(got.get(&super::super::Key::from(k)).unwrap().string(), field(k), "{k}");
        }
        for k in ["version", "validFrom_time_t", "validTo_time_t", "signatureTypeNID"] {
            assert_eq!(got.get(&super::super::Key::from(k)).unwrap().int().to_string(), field(k), "{k}");
        }
        let Some(Value::Array(subj)) = got.get(&super::super::Key::from("subject")) else { panic!("subject") };
        assert_eq!(subj.get(&super::super::Key::from("O")).unwrap().string(), "บริษัท ทดสอบ จำกัด");
        assert_eq!(subj.get(&super::super::Key::from("CN")).unwrap().string(), "E2E Test Co");
        assert_eq!(decimal(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x11]), "335812727670730321937");
        assert!(x509_parse(&p.certs[0][..100]).is_none());
    }
}
