//! TOTP two-factor codes from RFC 6238 and HOTP (RFC 4226), with Base32 secrets (RFC 4648 section 6)
//! and `otpauth://totp/` URIs for `phai-qr` (`password+totp` in `docs/vpn.md`).
//!
//! HMAC-SHA-1 (phai-crypto) because every phone authenticator app requires it as the default
//! `otpauth://` hash.

const B32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

// SHA-1 and HMAC-SHA-1 are phai-crypto's (md.rs), as every hash of Phai (the owner, 2026-12-15: "ใช้ phai-cryto ด้วย",
// "ทั้ง vpn, ssh หรืออะไรก็แล้วแต่")
use phai_crypto::md::hmac_sha1;

/// HOTP value (RFC 4226 section 5.3) truncated to `digits` (6 or 8).
pub fn hotp(secret: &[u8], counter: u64, digits: u32) -> u32 {
    let mac = hmac_sha1(secret, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0f) as usize;
    let code = u32::from_be_bytes([
        mac[offset] & 0x7f,
        mac[offset + 1],
        mac[offset + 2],
        mac[offset + 3],
    ]);
    let modulo = 10u32.pow(digits.clamp(6, 8));
    code % modulo
}

/// 6-digit TOTP code at `unix_secs` with a 30-second time step (RFC 6238 section 4).
pub fn totp_at(secret: &[u8], unix_secs: u64) -> u32 {
    hotp(secret, unix_secs / 30, 6)
}

/// Verifies a 6-digit TOTP `code` allowing ±1 30-second step of clock drift, while refusing any
/// time step `<= last_used_step` so a captured 6-digit code cannot be replayed a second time!
/// Returns the accepted time step (`unix_secs / 30 + offset`) on match so the caller can persist it.
pub fn verify_totp(
    secret: &[u8],
    code_str: &str,
    unix_secs: u64,
    last_used_step: Option<u64>,
) -> Option<u64> {
    let trimmed = code_str.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let given = trimmed.parse::<u32>().ok()?;
    let now_step = unix_secs / 30;
    let mut matched_step = None;
    for candidate_step in [now_step.saturating_sub(1), now_step, now_step.saturating_add(1)] {
        if last_used_step.is_some_and(|used| candidate_step <= used) {
            continue;
        }
        let expected = hotp(secret, candidate_step, 6);
        if crate::ct_eq(&expected.to_be_bytes(), &given.to_be_bytes()) {
            matched_step = Some(candidate_step);
        }
    }
    matched_step
}

/// Unpadded Base32 encoding (RFC 4648 section 6, as expected by `otpauth://` QR codes).
pub fn base32_encode(secret: &[u8]) -> String {
    let mut out = String::with_capacity((secret.len() * 8).div_ceil(5));
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &b in secret {
        buf = (buf << 8) | (b as u32);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32_ALPHABET[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(B32_ALPHABET[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Decodes Base32 (case-insensitive, ignoring spaces, hyphens, and optional `=` padding).
pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for ch in s.trim().trim_end_matches('=').bytes() {
        if ch == b' ' || ch == b'-' {
            continue;
        }
        let val = match ch {
            b'A'..=b'Z' => (ch - b'A') as u32,
            b'a'..=b'z' => (ch - b'a') as u32,
            b'2'..=b'7' => (ch - b'2' + 26) as u32,
            _ => return None,
        };
        buf = (buf << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if bits >= 5 || (bits > 0 && (buf & ((1 << bits) - 1)) != 0) {
        return None;
    }
    Some(out)
}

/// Builds an `otpauth://totp/` URI ready to be rendered as a QR code by `phai-qr`.
pub fn otpauth_uri(issuer: &str, user: &str, secret: &[u8]) -> String {
    let pct = |s: &str| -> String {
        let mut o = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                o.push(b as char);
            } else {
                o.push_str(&format!("%{b:02X}"));
            }
        }
        o
    };
    let iss = pct(issuer);
    let usr = pct(user);
    let sec = base32_encode(secret);
    format!("otpauth://totp/{iss}:{usr}?secret={sec}&issuer={iss}&algorithm=SHA1&digits=6&period=30")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_appendix_b_sha1_vectors_and_replay_guard() {
        // RFC 6238 Appendix B: ASCII seed "12345678901234567890" (8-digit codes in the table)
        let seed = b"12345678901234567890";
        let vectors = [
            (59u64, 94_287_082u32),
            (1_111_111_109, 7_081_804),
            (1_111_111_111, 14_050_471),
            (1_234_567_890, 89_005_924),
            (2_000_000_000, 69_279_037),
            (20_000_000_000, 65_353_130),
        ];
        for (secs, expected8) in vectors {
            assert_eq!(hotp(seed, secs / 30, 8), expected8, "t={secs}");
        }

        // 6-digit verification with ±1 step tolerance and anti-replay
        let code_now = format!("{:06}", totp_at(seed, 1_234_567_890));
        let step = verify_totp(seed, &code_now, 1_234_567_890 + 25, None).unwrap();
        assert_eq!(step, 1_234_567_890 / 30);
        assert_eq!(
            verify_totp(seed, &code_now, 1_234_567_890 + 25, Some(step)),
            None,
            "replaying the same 6-digit TOTP code in the same or next window is refused"
        );
    }

    #[test]
    fn base32_and_otpauth_round_trip() {
        let secret = [0x50, 0x48, 0x41, 0x49, 0x56, 0x50, 0x4e, 0x31, 0x32, 0x33];
        let b32 = base32_encode(&secret);
        assert_eq!(base32_decode(&b32).as_deref(), Some(&secret[..]));
        let uri = otpauth_uri("Phai VPN", "somchai", &secret);
        assert!(uri.starts_with("otpauth://totp/Phai%20VPN:somchai?secret="));
    }
}
