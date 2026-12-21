//! PHP's hashes, random numbers and passwords: `hash`, `hash_hmac`, `hash_file`, `hash_equals`,
//! `md5`, `sha1`, `crc32`, `random_bytes`, `random_int`, `password_hash`, `password_verify`...
//!
//! The digests are phai-crypto's (MD5, SHA-256, SHA-384, SHA-512); SHA-1 (FIPS 180-4), CRC-32
//! (ISO-HDLC, as zlib's) and bcrypt (Provos and Mazieres, "A Future-Adaptable Password Scheme",
//! 1999, on Schneier's Blowfish, whose tables are the hex digits of pi, computed by
//! tools/pi-hex.py) are written here from their specifications. A password PHP hashed (`$2y$`, the
//! users already in a site's database) is verified here, and one hashed here PHP verifies.

use super::rt::{self, R};
use super::{Array, Value};

#[path = "blowfish_consts.rs"]
mod blowfish_consts;

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

fn hex(b: &[u8]) -> String {
    phai_crypto::hex(b)
}

/// A digest PHP's `hash()` knows: (name, its block for HMAC, the function).
type Digest = fn(&[u8]) -> Vec<u8>;

fn algo(name: &str) -> Option<(usize, Digest)> {
    Some(match name.to_ascii_lowercase().as_str() {
        "md5" => (64, |d| phai_crypto::md::md5(d).to_vec()),
        "sha1" => (64, |d| sha1(d).to_vec()),
        "sha256" => (64, |d| phai_crypto::Sha256::digest(d).to_vec()),
        "sha384" => (128, |d| phai_crypto::sha512::sha384(d).to_vec()),
        "sha512" => (128, |d| phai_crypto::sha512::Sha512::digest(d).to_vec()),
        "crc32b" => (4, |d| crc32(d).to_be_bytes().to_vec()),
        _ => return None,
    })
}

/// The names [`algo`] knows, as `hash_algos()` lists them.
const ALGOS: &[&str] = &["md5", "sha1", "sha256", "sha384", "sha512", "crc32b"];

fn out(d: Vec<u8>, binary: bool) -> Value {
    if binary {
        Value::from_bytes(d)
    } else {
        Value::from(hex(&d))
    }
}

fn bad_algo(f: &str) -> rt::Throw {
    rt::error("ValueError", &format!("{f}(): Argument #1 ($algo) must be a valid hashing algorithm"))
}

/// `hash($algo, $data, $binary = false)`.
pub fn hash(a: &[Value]) -> R {
    let Some((_, d)) = algo(&arg(a, 0).string()) else { return Err(bad_algo("hash")) };
    Ok(out(d(&arg(a, 1).bytes()), arg(a, 2).truthy()))
}

/// HMAC (RFC 2104) over any of the digests.
fn hmac(block: usize, d: Digest, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > block { d(key) } else { key.to_vec() };
    k.resize(block, 0);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(data);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&d(&inner));
    d(&outer)
}

/// `hash_hmac($algo, $data, $key, $binary = false)`.
pub fn hash_hmac(a: &[Value]) -> R {
    let name = arg(a, 0).string();
    let Some((block, d)) = algo(&name).filter(|_| !name.eq_ignore_ascii_case("crc32b")) else {
        return Err(rt::error("ValueError", "hash_hmac(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm"));
    };
    Ok(out(hmac(block, d, &arg(a, 2).bytes(), &arg(a, 1).bytes()), arg(a, 3).truthy()))
}

/// `hash_file($algo, $filename, $binary = false)`: false when the file cannot be read.
pub fn hash_file(a: &[Value]) -> R {
    let Some((_, d)) = algo(&arg(a, 0).string()) else { return Err(bad_algo("hash_file")) };
    match std::fs::read(super::file::path(&arg(a, 1))) {
        Ok(b) => Ok(out(d(&b), arg(a, 2).truthy())),
        Err(e) => {
            eprintln!("PHP Warning: hash_file({}): Failed to open stream: {e}", arg(a, 1));
            Ok(Value::Bool(false))
        }
    }
}

/// `hash_algos()`.
pub fn hash_algos(_: &[Value]) -> Value {
    Value::from(Array::from_values(ALGOS.iter().map(|n| Value::from(*n))))
}

/// `hash_equals($known, $user)`: in time that does not depend on where they differ.
pub fn hash_equals(a: &[Value]) -> R {
    let (k, u) = (arg(a, 0), arg(a, 1));
    for (i, v) in [(1, &k), (2, &u)] {
        if !v.is_string() {
            let what = if i == 1 { "#1 ($known_string)" } else { "#2 ($user_string)" };
            return Err(rt::error("TypeError", &format!("hash_equals(): Argument {what} must be of type string, {} given", rt::type_name(v))));
        }
    }
    Ok(Value::Bool(same(&k.bytes(), &u.bytes())))
}

/// Equal, compared in time that depends only on the lengths.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `md5($s, $binary = false)`.
pub fn md5(a: &[Value]) -> Value {
    out(phai_crypto::md::md5(&arg(a, 0).bytes()).to_vec(), arg(a, 1).truthy())
}

/// `sha1($s, $binary = false)`.
pub fn sha1_fn(a: &[Value]) -> Value {
    out(sha1(&arg(a, 0).bytes()).to_vec(), arg(a, 1).truthy())
}

/// `md5_file`, `sha1_file`: false when the file cannot be read.
pub fn md5_file(a: &[Value]) -> Value {
    std::fs::read(super::file::path(&arg(a, 0))).map_or(Value::Bool(false), |b| out(phai_crypto::md::md5(&b).to_vec(), arg(a, 1).truthy()))
}

pub fn sha1_file(a: &[Value]) -> Value {
    std::fs::read(super::file::path(&arg(a, 0))).map_or(Value::Bool(false), |b| out(sha1(&b).to_vec(), arg(a, 1).truthy()))
}

/// `crc32($s)`.
pub fn crc32_fn(a: &[Value]) -> Value {
    Value::Int(crc32(&arg(a, 0).bytes()) as i64)
}

/// SHA-1 (FIPS 180-4, 6.1).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    let mut w = [0u32; 80];
    for block in msg.as_chunks::<64>().0 {
        for (t, c) in block.as_chunks::<4>().0.iter().enumerate() {
            w[t] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for t in 16..80 {
            w[t] = (w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (t, wt) in w.iter().enumerate() {
            let (f, k) = match t {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let tmp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wt);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// CRC-32 as zlib's and PHP's `crc32()` (polynomial 0x04C11DB7, reflected).
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

// ---- random -------------------------------------------------------------------------------

/// Bytes from the kernel's randomness (sessions' ids, tokens).
pub fn fill(b: &mut [u8]) {
    crate::secure::random(b);
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    fill(&mut b);
    u64::from_le_bytes(b)
}

/// A number from `min` to `max`, every one as likely (no modulo bias).
fn uniform(min: i64, max: i64) -> i64 {
    let span = (max as i128 - min as i128) as u128 + 1;
    if span > u64::MAX as u128 {
        return random_u64() as i64;
    }
    let span = span as u64;
    let zone = u64::MAX - (u64::MAX % span + 1) % span;
    loop {
        let r = random_u64();
        if r <= zone {
            return (min as i128 + (r % span) as i128) as i64;
        }
    }
}

/// `random_bytes($length)`.
pub fn random_bytes(a: &[Value]) -> R {
    let n = arg(a, 0).int();
    if n < 1 {
        return Err(rt::error("ValueError", "random_bytes(): Argument #1 ($length) must be greater than 0"));
    }
    if n > 1 << 30 {
        return Err(rt::error("ValueError", "random_bytes(): Argument #1 ($length) is too large"));
    }
    let mut b = vec![0u8; n as usize];
    fill(&mut b);
    Ok(Value::from_bytes(b))
}

/// `random_int($min, $max)`.
pub fn random_int(a: &[Value]) -> R {
    let (min, max) = (arg(a, 0).int(), arg(a, 1).int());
    if min > max {
        return Err(rt::error("ValueError", "random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)"));
    }
    Ok(Value::Int(uniform(min, max)))
}

/// `mt_rand()`, `rand()`: with no arguments 0 to 2^31-1; with two, between them (either order for `rand`).
pub fn mt_rand(a: &[Value]) -> Value {
    if a.len() < 2 {
        return Value::Int(uniform(0, i32::MAX as i64));
    }
    let (x, y) = (arg(a, 0).int(), arg(a, 1).int());
    Value::Int(if x <= y { uniform(x, y) } else { uniform(y, x) })
}

/// `mt_getrandmax()`, `getrandmax()`.
pub fn getrandmax(_: &[Value]) -> Value {
    Value::Int(i32::MAX as i64)
}

/// `lcg_value()`: a float in (0, 1).
pub fn lcg_value(_: &[Value]) -> Value {
    Value::Float(((random_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64)
}

/// `uniqid($prefix = "", $more_entropy = false)`: the time in hex (8 digits of seconds, 5 of
/// microseconds), as PHP writes it.
pub fn uniqid(a: &[Value]) -> Value {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let mut s = format!("{}{:08x}{:05x}", arg(a, 0), now.as_secs(), now.subsec_micros());
    if arg(a, 1).truthy() {
        s.push_str(&format!(".{:08}", uniform(0, 99_999_999)));
    }
    Value::from(s)
}

// ---- bcrypt -------------------------------------------------------------------------------

struct Blowfish {
    p: [u32; 18],
    s: [[u32; 256]; 4],
}

impl Blowfish {
    fn initial() -> Blowfish {
        Blowfish { p: blowfish_consts::P, s: blowfish_consts::S }
    }

    #[inline]
    fn f(&self, x: u32) -> u32 {
        let [a, b, c, d] = x.to_be_bytes();
        (self.s[0][a as usize].wrapping_add(self.s[1][b as usize]) ^ self.s[2][c as usize]).wrapping_add(self.s[3][d as usize])
    }

    #[inline]
    fn encrypt(&self, l: u32, r: u32) -> (u32, u32) {
        let (mut l, mut r) = (l, r);
        for i in (0..16).step_by(2) {
            l ^= self.p[i];
            r ^= self.f(l);
            r ^= self.p[i + 1];
            l ^= self.f(r);
        }
        (r ^ self.p[17], l ^ self.p[16])
    }

    /// ExpandKey(state, salt, key) of the paper; `salt` None is the all-zero salt.
    fn expand(&mut self, salt: Option<&[u32; 4]>, key: &[u8]) {
        let mut k = 0;
        for p in self.p.iter_mut() {
            let mut w = 0u32;
            for _ in 0..4 {
                w = (w << 8) | key[k] as u32;
                k = (k + 1) % key.len();
            }
            *p ^= w;
        }
        let (mut l, mut r) = (0u32, 0u32);
        let mut j = 0;
        let mut next = |l: &mut u32, r: &mut u32| {
            if let Some(s) = salt {
                *l ^= s[j];
                *r ^= s[j + 1];
                j = (j + 2) % 4;
            }
        };
        for i in (0..18).step_by(2) {
            next(&mut l, &mut r);
            (l, r) = self.encrypt(l, r);
            self.p[i] = l;
            self.p[i + 1] = r;
        }
        for b in 0..4 {
            for i in (0..256).step_by(2) {
                next(&mut l, &mut r);
                (l, r) = self.encrypt(l, r);
                self.s[b][i] = l;
                self.s[b][i + 1] = r;
            }
        }
    }
}

const BCRYPT_ABC: &[u8; 64] = b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

fn b64_encode(b: &[u8]) -> String {
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        let chars = c.len() + 1;
        for k in 0..chars {
            out.push(BCRYPT_ABC[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    out
}

fn b64_decode(s: &str, len: usize) -> Option<Vec<u8>> {
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = Vec::new();
    for c in s.bytes() {
        let v = BCRYPT_ABC.iter().position(|&x| x == c)? as u32;
        bits = bits << 6 | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            if out.len() == len {
                break;
            }
        }
    }
    (out.len() == len).then_some(out)
}

/// bcrypt: the 60 characters `$2y$CC$` + salt (22) + hash (31).
pub fn bcrypt(password: &[u8], cost: u32, salt: &[u8; 16]) -> String {
    let mut key: Vec<u8> = password.iter().copied().take(72).collect();
    if key.len() < 72 {
        key.push(0);
    }
    let sw: [u32; 4] = std::array::from_fn(|i| u32::from_be_bytes([salt[i * 4], salt[i * 4 + 1], salt[i * 4 + 2], salt[i * 4 + 3]]));
    let mut bf = Blowfish::initial();
    bf.expand(Some(&sw), &key);
    let salt_bytes: Vec<u8> = salt.to_vec();
    for _ in 0..1u64 << cost {
        bf.expand(None, &key);
        bf.expand(None, &salt_bytes);
    }
    let mut c: Vec<u32> = b"OrpheanBeholderScryDoubt".as_chunks::<4>().0.iter().map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).collect();
    for _ in 0..64 {
        for i in (0..6).step_by(2) {
            (c[i], c[i + 1]) = bf.encrypt(c[i], c[i + 1]);
        }
    }
    let raw: Vec<u8> = c.iter().flat_map(|w| w.to_be_bytes()).collect();
    format!("$2y${cost:02}${}{}", b64_encode(salt), b64_encode(&raw[..23]))
}

/// A bcrypt hash read: (cost, salt) when it is one.
fn bcrypt_parts(hash: &str) -> Option<(u32, [u8; 16])> {
    let rest = hash.strip_prefix("$2y$").or_else(|| hash.strip_prefix("$2b$")).or_else(|| hash.strip_prefix("$2a$"))?;
    if hash.len() != 60 {
        return None;
    }
    let cost: u32 = rest.get(..2)?.parse().ok()?;
    if !(4..=31).contains(&cost) || rest.as_bytes().get(2) != Some(&b'$') {
        return None;
    }
    let salt = b64_decode(rest.get(3..25)?, 16)?;
    Some((cost, salt.try_into().ok()?))
}

/// `password_hash($password, $algo, $options = [])`: bcrypt (PASSWORD_DEFAULT, PASSWORD_BCRYPT),
/// cost 10 unless `$options['cost']` says.
pub fn password_hash(a: &[Value]) -> R {
    let algo = arg(a, 1);
    let bcrypt_algo = algo.is_null() || matches!(algo.string().as_str(), "2y" | "1");
    if !bcrypt_algo {
        return Err(rt::error("ValueError", "password_hash(): Argument #2 ($algo) must be a valid password hashing algorithm"));
    }
    let cost = match arg(a, 2).as_array().and_then(|o| o.get(&"cost".into()).cloned()) {
        Some(c) => c.int(),
        None => 10,
    };
    if !(4..=31).contains(&cost) {
        return Err(rt::error("ValueError", &format!("password_hash(): Argument #3 ($options) must contain a \"cost\" value between 4 and 31, {cost} given")));
    }
    let mut salt = [0u8; 16];
    fill(&mut salt);
    Ok(Value::from(bcrypt(&arg(a, 0).bytes(), cost as u32, &salt)))
}

/// `password_verify($password, $hash)`: bcrypt (`$2y$`, `$2b$`, `$2a$`) and SHA-512-crypt (`$6$`).
pub fn password_verify(a: &[Value]) -> Value {
    let pw = arg(a, 0).bytes().into_owned();
    let hash = arg(a, 1).string();
    if let Some((cost, salt)) = bcrypt_parts(&hash) {
        let mine = bcrypt(&pw, cost, &salt);
        // as PHP compares crypt()'s answer with the hash, after the `$2y$` / `$2b$` / `$2a$`
        return Value::Bool(same(&mine.as_bytes()[4..], &hash.as_bytes()[4..]));
    }
    if hash.starts_with("$6$") {
        return Value::Bool(phai_crypto::shacrypt::verify(&pw, &hash));
    }
    Value::Bool(false)
}

/// `password_needs_rehash($hash, $algo, $options = [])`.
pub fn password_needs_rehash(a: &[Value]) -> Value {
    let cost = arg(a, 2).as_array().and_then(|o| o.get(&"cost".into()).cloned()).map_or(10, |c| c.int());
    Value::Bool(bcrypt_parts(&arg(a, 0).string()).is_none_or(|(c, _)| c as i64 != cost))
}

/// `password_get_info($hash)`.
pub fn password_get_info(a: &[Value]) -> Value {
    let mut out = Array::new();
    let mut opts = Array::new();
    match bcrypt_parts(&arg(a, 0).string()) {
        Some((cost, _)) => {
            out.set("algo".into(), Value::from("2y"));
            out.set("algoName".into(), Value::from("bcrypt"));
            opts.set("cost".into(), Value::Int(cost as i64));
        }
        None => {
            out.set("algo".into(), Value::Null);
            out.set("algoName".into(), Value::from("unknown"));
        }
    }
    out.set("options".into(), Value::from(opts));
    Value::from(out)
}
