//! PBKDF2 (RFC 8018 section 5.2) over HMAC-SHA-1, -SHA-256 or -SHA-512, and the hashes LUKS
//! names by their strings ("sha1", "sha256", "sha512"): LUKS2's key digest and pbkdf2 keyslots,
//! and LUKS1's (docs/disk-encryption.md, ข1). SHA-1 is here only to read old LUKS1 headers
//! (LUKS2 4.6 asks for it); nothing new is made with it.

use crate::sha512::Sha512;
use crate::Sha256;

/// A hash a LUKS header names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
    Sha512,
}

impl Hash {
    /// The hash a header's string names, or None for one Phai does not have.
    pub fn from_name(name: &str) -> Option<Hash> {
        match name {
            "sha1" => Some(Hash::Sha1),
            "sha256" => Some(Hash::Sha256),
            "sha512" => Some(Hash::Sha512),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "sha1",
            Hash::Sha256 => "sha256",
            Hash::Sha512 => "sha512",
        }
    }

    /// The digest's length in bytes.
    pub fn len(self) -> usize {
        match self {
            Hash::Sha1 => 20,
            Hash::Sha256 => 32,
            Hash::Sha512 => 64,
        }
    }

    fn block(self) -> usize {
        match self {
            Hash::Sha1 | Hash::Sha256 => 64,
            Hash::Sha512 => 128,
        }
    }

    /// The digest of the parts, one after another.
    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        match self {
            Hash::Sha1 => crate::md::sha1(&parts.concat()).to_vec(),
            Hash::Sha256 => {
                let mut s = Sha256::new();
                for p in parts {
                    s.update(p);
                }
                s.finish().to_vec()
            }
            Hash::Sha512 => {
                let mut s = Sha512::new();
                for p in parts {
                    s.update(p);
                }
                s.finish().to_vec()
            }
        }
    }
}

/// HMAC with its key's two padded blocks hashed once (RFC 2104), so PBKDF2's many rounds hash
/// only their own bytes.
enum Mac {
    Sha1 { ipad: [u8; 64], opad: [u8; 64] },
    Sha256 { inner: Sha256, outer: Sha256 },
    Sha512 { inner: Sha512, outer: Sha512 },
}

impl Mac {
    fn new(h: Hash, key: &[u8]) -> Mac {
        let block = h.block();
        let mut k = vec![0u8; block];
        if key.len() > block {
            let d = h.digest(&[key]);
            k[..d.len()].copy_from_slice(&d);
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
        let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
        k.fill(0);
        match h {
            Hash::Sha1 => Mac::Sha1 { ipad: ipad[..].try_into().unwrap(), opad: opad[..].try_into().unwrap() },
            Hash::Sha256 => {
                let (mut inner, mut outer) = (Sha256::new(), Sha256::new());
                inner.update(&ipad);
                outer.update(&opad);
                Mac::Sha256 { inner, outer }
            }
            Hash::Sha512 => {
                let (mut inner, mut outer) = (Sha512::new(), Sha512::new());
                inner.update(&ipad);
                outer.update(&opad);
                Mac::Sha512 { inner, outer }
            }
        }
    }

    /// The MAC of `parts` into `out` (the digest's length).
    fn mac(&self, parts: &[&[u8]], out: &mut [u8]) {
        match self {
            Mac::Sha1 { ipad, opad } => {
                let mut m = ipad.to_vec();
                for p in parts {
                    m.extend_from_slice(p);
                }
                let inner = crate::md::sha1(&m);
                let mut m = opad.to_vec();
                m.extend_from_slice(&inner);
                out.copy_from_slice(&crate::md::sha1(&m));
            }
            Mac::Sha256 { inner, outer } => {
                let mut i = inner.clone();
                for p in parts {
                    i.update(p);
                }
                let d = i.finish();
                let mut o = outer.clone();
                o.update(&d);
                out.copy_from_slice(&o.finish());
            }
            Mac::Sha512 { inner, outer } => {
                let mut i = inner.clone();
                for p in parts {
                    i.update(p);
                }
                let d = i.finish();
                let mut o = outer.clone();
                o.update(&d);
                out.copy_from_slice(&o.finish());
            }
        }
    }
}

/// HMAC of `data` under `key` with `h`.
pub fn hmac(h: Hash, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; h.len()];
    Mac::new(h, key).mac(&[data], &mut out);
    out
}

/// PBKDF2 (RFC 8018 5.2) of `password` with `salt` and `iterations` rounds of HMAC-`h`, filling
/// `out`. `iterations` of 0 is taken as 1.
pub fn pbkdf2(h: Hash, password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    let mac = Mac::new(h, password);
    let hl = h.len();
    let mut u = vec![0u8; hl];
    let mut next = vec![0u8; hl];
    for (i, chunk) in out.chunks_mut(hl).enumerate() {
        let index = (i as u32 + 1).to_be_bytes();
        mac.mac(&[salt, &index], &mut u);
        let mut t = u.clone();
        for _ in 1..iterations.max(1) {
            mac.mac(&[&u], &mut next);
            std::mem::swap(&mut u, &mut next);
            for (a, b) in t.iter_mut().zip(&u) {
                *a ^= b;
            }
        }
        chunk.copy_from_slice(&t[..chunk.len()]);
        t.fill(0);
    }
    u.fill(0);
    next.fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn run(h: Hash, p: &[u8], s: &[u8], c: u32, len: usize) -> String {
        let mut out = vec![0u8; len];
        pbkdf2(h, p, s, c, &mut out);
        hex(&out)
    }

    /// RFC 6070's PBKDF2-HMAC-SHA1 vectors (the long 16,777,216-round one left out: too slow
    /// for a unit test).
    #[test]
    fn rfc6070_sha1() {
        assert_eq!(run(Hash::Sha1, b"password", b"salt", 1, 20), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(run(Hash::Sha1, b"password", b"salt", 2, 20), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
        assert_eq!(run(Hash::Sha1, b"password", b"salt", 4096, 20), "4b007901b765489abead49d926f721d065a429c1");
        assert_eq!(
            run(Hash::Sha1, b"passwordPASSWORDpassword", b"saltSALTsaltSALTsaltSALTsaltSALTsalt", 4096, 25),
            "3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038"
        );
        assert_eq!(run(Hash::Sha1, b"pass\0word", b"sa\0lt", 4096, 16), "56fa6aa75548099dcc37d7f03425e0c3");
    }

    /// PBKDF2-HMAC-SHA256 from RFC 7914 section 11, and SHA-256/SHA-512 against Python's
    /// hashlib.pbkdf2_hmac (a reference program).
    #[test]
    fn rfc7914_and_hashlib() {
        assert_eq!(
            run(Hash::Sha256, b"passwd", b"salt", 1, 64),
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc\
             49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783"
        );
        assert_eq!(
            run(Hash::Sha256, b"Password", b"NaCl", 80000, 64),
            "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56\
             a1d425a1225833549adb841b51c9b3176a272bdebba1d078478f62b397f33c8d"
        );
        assert_eq!(run(Hash::Sha256, b"phai", b"salt-of-luks", 1000, 32), HASHLIB_SHA256);
        assert_eq!(run(Hash::Sha512, b"phai", b"salt-of-luks", 1000, 80), HASHLIB_SHA512);
    }

    const HASHLIB_SHA256: &str = "8aeebd33095fafe38fd331f9eb31da09ab9ebb2be346e037962f08f0a34a40aa";
    const HASHLIB_SHA512: &str = "6408d368739cbb44e195f71e81c8eb6c395e4e74441638424b871cc8477745bbb74c3f17c1f1d7ec36b370af0d8eedc8\
                                  df1f4644d6f414e420331d7f1978538ba63d811bfe41b972adcb4c859655bda0";

    /// HMAC by RFC 4231 test case 2, and a key longer than the block (case 6).
    #[test]
    fn hmac_rfc4231() {
        assert_eq!(
            hex(&hmac(Hash::Sha256, b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac(Hash::Sha512, &[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f352\
             6b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598"
        );
    }
}
