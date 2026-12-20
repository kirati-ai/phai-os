//! SHA-512 crypt, the `$6$` password hashes of /etc/shadow, from Ulrich Drepper's specification
//! "Unix crypt using SHA-256 and SHA-512" (2008, the one musl and glibc follow). A password is never
//! kept, only this hash, made with a random salt and checked by the system's own login.

use alloc::{format, string::String, vec::Vec};
use crate::sha512::Sha512;

/// The alphabet of crypt's own base 64 (not RFC 4648's).
const ITOA64: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The rounds when none are asked (the specification's default; then "rounds=" is not written).
pub const DEFAULT_ROUNDS: u32 = 5000;

/// The hash of `password` with `salt` (at most 16 bytes are used; it must not hold `$` or `:`) and
/// `rounds` (None: 5000, unwritten; otherwise clamped to 1000..=999999999 and written).
pub fn sha512_crypt(password: &[u8], salt: &[u8], rounds: Option<u32>) -> String {
    let s = &salt[..salt.len().min(16)];
    let r = rounds.map_or(DEFAULT_ROUNDS, |r| r.clamp(1000, 999_999_999));
    let p = password;
    // steps 4-8: B = H(P S P)
    let b = {
        let mut h = Sha512::new();
        h.update(p);
        h.update(s);
        h.update(p);
        h.finish()
    };
    // steps 1-3, 9-12: A = H(P S, B for each 64 bytes of P, then by the bits of P's length)
    let a = {
        let mut h = Sha512::new();
        h.update(p);
        h.update(s);
        let mut n = p.len();
        while n > 64 {
            h.update(&b);
            n -= 64;
        }
        h.update(&b[..n]);
        let mut n = p.len();
        while n > 0 {
            if n & 1 == 1 {
                h.update(&b);
            } else {
                h.update(p);
            }
            n >>= 1;
        }
        h.finish()
    };
    // steps 13-16: P' from H(P repeated |P| times)
    let dp = {
        let mut h = Sha512::new();
        for _ in 0..p.len() {
            h.update(p);
        }
        h.finish()
    };
    let p2: Vec<u8> = (0..p.len()).map(|i| dp[i % 64]).collect();
    // steps 17-20: S' from H(S repeated 16 + A[0] times)
    let ds = {
        let mut h = Sha512::new();
        for _ in 0..16 + a[0] as usize {
            h.update(s);
        }
        h.finish()
    };
    let s2: Vec<u8> = (0..s.len()).map(|i| ds[i % 64]).collect();
    // step 21: the rounds
    let mut c = a;
    for i in 0..r {
        let mut h = Sha512::new();
        if i & 1 == 1 {
            h.update(&p2);
        } else {
            h.update(&c);
        }
        if i % 3 != 0 {
            h.update(&s2);
        }
        if i % 7 != 0 {
            h.update(&p2);
        }
        if i & 1 == 1 {
            h.update(&c);
        } else {
            h.update(&p2);
        }
        c = h.finish();
    }
    // step 22: the text, the bytes taken in the specification's order
    let mut out = String::from("$6$");
    if rounds.is_some() {
        out += &format!("rounds={r}$");
    }
    out += &String::from_utf8_lossy(s);
    out.push('$');
    let mut put = |b2: u8, b1: u8, b0: u8, n: usize| {
        let mut w = (b2 as u32) << 16 | (b1 as u32) << 8 | b0 as u32;
        for _ in 0..n {
            out.push(ITOA64[(w & 0x3f) as usize] as char);
            w >>= 6;
        }
    };
    let mut i = 0;
    let (mut x, mut y, mut z) = (0usize, 21usize, 42usize);
    while i < 21 {
        put(c[x], c[y], c[z], 4);
        // the next triple turns the three places: (0,21,42) (22,43,1) (44,2,23) ...
        let (nx, ny, nz) = ((y + 1) % 63, (z + 1) % 63, (x + 1) % 63);
        (x, y, z) = (nx, ny, nz);
        i += 1;
    }
    put(0, 0, c[63], 2);
    // everything derived from the password (the hashes wipe their own state when dropped)
    let (mut b, mut a, mut dp, mut p2) = (b, a, dp, p2);
    crate::zeroize(&mut b);
    crate::zeroize(&mut a);
    crate::zeroize(&mut dp);
    crate::zeroize(&mut p2);
    out
}

/// A salt of 16 characters of crypt's alphabet from random bytes.
pub fn salt(random: &[u8; 16]) -> String {
    random.iter().map(|b| ITOA64[(b & 0x3f) as usize] as char).collect()
}

/// Whether `password` gives `hash` (a `$6$` hash as /etc/shadow keeps it).
/// The longest password [`verify`] works on: steps 13-16 hash the password once per byte of it,
/// so the work grows as the square of its length (64 KiB took 20 s): anything longer is wrong
/// at once (phai-ssh's audit, 2026-12-09; OpenSSH stops at 1024).
pub const MAX_PASSWORD: usize = 4096;

pub fn verify(password: &[u8], hash: &str) -> bool {
    if password.len() > MAX_PASSWORD {
        return false;
    }
    let Some(rest) = hash.strip_prefix("$6$") else { return false };
    let (rounds, rest) = match rest.strip_prefix("rounds=").and_then(|r| r.split_once('$')) {
        Some((n, r)) => match n.parse::<u32>() {
            Ok(n) => (Some(n), r),
            Err(_) => return false,
        },
        None => (None, rest),
    };
    let Some((salt, _)) = rest.rsplit_once('$') else { return false };
    let made = sha512_crypt(password, salt.as_bytes(), rounds);
    // the same length, compared without stopping early
    made.len() == hash.len() && made.bytes().zip(hash.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specification's own examples, and OpenSSL 3.5's `passwd -6` (the same for these).
    #[test]
    fn as_the_specification_and_openssl() {
        assert_eq!(sha512_crypt(b"Hello world!", b"saltstring", None), "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1");
        assert_eq!(sha512_crypt(b"Hello world!", b"saltstringsaltstring", Some(10000)), "$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v.");
        // a salt longer than 16 is cut (openssl passwd -6 -salt toolongsaltstring)
        assert_eq!(sha512_crypt(b"This is just a test", b"toolongsaltstring", None), "$6$toolongsaltstrin$lQ8jolhgVRVhY4b5pZKaysCLi0QBxGoNeKQzQ3glMhwllF7oGDZxUhx1yxdYcz/e1JSbq3y6JMxxl8audkUEm0");
        assert_eq!(sha512_crypt(b"Hello world!", b"saltstringsaltstring", None), "$6$saltstringsaltst$e.3mR68CqZEpesEX1HlFZT6sEanSOjM/b5UoDyDo00a8syek2cJldMjrbtKP86.FJvzluVR7nc3DNzelAwTxj.");
        // a Thai password in UTF-8 (printf 'รหัสไทย 123' | openssl passwd -6 -salt thaisalt -stdin)
        assert_eq!(sha512_crypt("รหัสไทย 123".as_bytes(), b"thaisalt", None), "$6$thaisalt$AbWWmd6wh8GxBsCLPwKkV4HbrhZwjObr/Gce/6eChD3UKYEnOlb14JVsk.NuXTJxFH1mY9w563JGrdqaktQyz.");
    }

    #[test]
    fn verify_takes_the_right_password_only() {
        let h = sha512_crypt(b"pai", salt(&[7; 16]).as_bytes(), None);
        assert!(verify(b"pai", &h));
        assert!(!verify(b"pai ", &h) && !verify(b"", &h));
        assert!(verify(b"Hello world!", "$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v."));
        assert!(!verify(b"x", "$1$md5$no") && !verify(b"x", "!"));
        assert!(salt(&[255; 16]).bytes().all(|c| ITOA64.contains(&c)) && salt(&[0; 16]).len() == 16);
    }
}
