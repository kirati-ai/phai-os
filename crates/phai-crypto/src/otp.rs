//! One-time codes for a second step at sign-in (docs/decisions.md 2026-12-16): HOTP (RFC 4226), TOTP (RFC 6238,
//! HMAC-SHA-1, 6 digits, 30 s: what authenticator apps read from an `otpauth://` QR) and base32 (RFC 4648 6) for
//! the secret. Works with no network: the phone and the machine only share the secret and the time.
//!
//! What if: the phone's clock is a little off (the step before and after count, ±30 s, RFC 6238 5.2); a code is
//! used again (one watched over a shoulder: [`check`] takes the last step used and refuses it and any before);
//! the code is typed with spaces or a dash ("123 456") (they go); letters, too few or too many digits (refused);
//! the clock before 1970 (step 0). Codes are compared in the same time wherever they differ.

use alloc::{format, string::String, vec::Vec};
use crate::md::hmac_sha1;

/// RFC 4226 5.3: the `digits`-digit code for `counter`.
pub fn hotp(secret: &[u8], counter: u64, digits: u32) -> u32 {
    let h = hmac_sha1(secret, &counter.to_be_bytes());
    let o = (h[19] & 0x0f) as usize;
    let bin = (u32::from(h[o] & 0x7f) << 24) | (u32::from(h[o + 1]) << 16) | (u32::from(h[o + 2]) << 8) | u32::from(h[o + 3]);
    bin % 10u32.pow(digits)
}

/// The seconds of one step (RFC 6238 4.1's X, the default).
pub const STEP: u64 = 30;
/// How many digits Phai's codes have.
pub const DIGITS: u32 = 6;

/// RFC 6238 4.2: the step of `unix` seconds.
pub fn step(unix: u64) -> u64 {
    unix / STEP
}

/// The 6-digit code at `unix`, as the phone shows it ("012345").
pub fn totp(secret: &[u8], unix: u64) -> String {
    format!("{:06}", hotp(secret, step(unix), DIGITS))
}

/// `typed` against the codes of the steps around `unix` (one before, now, one after), each later than `last_used`
/// (the step used last, none: never): the step it matched, to keep as the new `last_used`.
pub fn check(secret: &[u8], typed: &str, unix: u64, last_used: Option<u64>) -> Option<u64> {
    let digits: String = typed.chars().filter(|c| !matches!(c, ' ' | '-' | '\u{a0}')).collect();
    if digits.len() != DIGITS as usize || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let now = step(unix);
    let mut found = None;
    // every candidate compared, the same work wherever the match is
    for s in [now.saturating_sub(1), now, now + 1] {
        let code = format!("{:06}", hotp(secret, s, DIGITS));
        let same = code.bytes().zip(digits.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
        if same && last_used.is_none_or(|l| s > l) && found.is_none() {
            found = Some(s);
        }
    }
    found
}

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 6, without the `=` padding (as `otpauth://` URIs carry it).
pub fn base32(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    for chunk in data.chunks(5) {
        let mut b = [0u8; 5];
        b[..chunk.len()].copy_from_slice(chunk);
        let n = u64::from_be_bytes([0, 0, 0, b[0], b[1], b[2], b[3], b[4]]);
        let chars = (chunk.len() * 8).div_ceil(5);
        for i in 0..chars {
            out.push(B32[((n >> (35 - i * 5)) & 31) as usize] as char);
        }
    }
    out
}

/// [`base32`] back: letters of either case, `=` and spaces ignored; None for any other letter.
pub fn from_base32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !matches!(c, b'=' | b' ')) {
        let v = B32.iter().position(|x| *x == c.to_ascii_uppercase())? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4226 Appendix D: the secret "12345678901234567890", counters 0 to 9.
    #[test]
    fn hotp_of_rfc_4226() {
        let want = [755224, 287082, 359152, 969429, 338314, 254676, 287922, 162583, 399871, 520489];
        for (c, w) in want.iter().enumerate() {
            assert_eq!(hotp(b"12345678901234567890", c as u64, 6), *w, "counter {c}");
        }
    }

    /// RFC 6238 Appendix B, SHA-1, 8 digits; and the 6-digit code Phai shows is its last six.
    #[test]
    fn totp_of_rfc_6238() {
        let k = b"12345678901234567890";
        for (t, w) in [(59u64, 94287082u32), (1111111109, 7081804), (1111111111, 14050471), (1234567890, 89005924), (2000000000, 69279037), (20000000000, 65353130)] {
            assert_eq!(hotp(k, step(t), 8), w, "T = {t}");
            assert_eq!(totp(k, t), format!("{:06}", w % 1_000_000));
        }
    }

    /// The steps around now count once each, never again nor one before it; what is typed is read kindly but strictly.
    #[test]
    fn a_code_counts_once() {
        let k = b"12345678901234567890";
        let t = 1234567890;
        let code = totp(k, t);
        assert_eq!(check(k, &code, t, None), Some(step(t)));
        assert_eq!(check(k, &code, t, Some(step(t))), None, "used already");
        assert_eq!(check(k, &format!("{} {}", &code[..3], &code[3..]), t, None), Some(step(t)), "a space typed");
        assert_eq!(check(k, &totp(k, t - 30), t, None), Some(step(t) - 1), "the phone 30 s behind");
        assert_eq!(check(k, &totp(k, t + 30), t, None), Some(step(t) + 1), "30 s ahead");
        assert_eq!(check(k, &totp(k, t - 90), t, None), None, "too old");
        assert_eq!(check(k, &totp(k, t - 30), t, Some(step(t))), None, "before the last used");
        for bad in ["", "12345", "1234567", "12345a", "๑๒๓๔๕๖", "１２３４５６"] {
            assert_eq!(check(k, bad, t, None), None, "{bad:?}");
        }
        assert_eq!(check(k, &totp(k, 0), 0, None), Some(0), "1970");
    }

    /// RFC 4648 10's vectors (no padding), and back.
    #[test]
    fn base32_of_rfc_4648() {
        for (raw, b) in [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foob", "MZXW6YQ"), ("fooba", "MZXW6YTB"), ("foobar", "MZXW6YTBOI")] {
            assert_eq!(base32(raw.as_bytes()), b);
            assert_eq!(from_base32(b).unwrap(), raw.as_bytes());
        }
        assert_eq!(from_base32("mzxw6ytboi======").unwrap(), b"foobar");
        assert_eq!(from_base32("MZ1W"), None, "1 is no base32 letter");
        let secret: Vec<u8> = (0..20).collect();
        assert_eq!(from_base32(&base32(&secret)).unwrap(), secret);
    }
}
