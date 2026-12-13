//! TOTP two-factor codes from RFC 6238 and HOTP (RFC 4226), with Base32 secrets (RFC 4648 section 6)
//! and `otpauth://totp/` URIs for `phai-qr` (`password+totp` in `docs/vpn.md`).
//!
//! Includes FIPS 180-4 SHA-1 solely for HMAC-SHA-1, which every phone authenticator app requires as
//! the default `otpauth://` hash.

const B32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// SHA-1 digest (FIPS 180-4 section 6.1), used solely inside HMAC-SHA-1 for RFC 4226 / RFC 6238 TOTP.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let bits = (data.len() as u64).wrapping_mul(8);
    let full_len = data.len() / 64 * 64;
    let mut tail = data[full_len..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bits.to_be_bytes());

    for chunk in data[..full_len].chunks_exact(64).chain(tail.chunks_exact(64)) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc_u32),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    inner.extend(k.iter().map(|b| b ^ 0x36));
    inner.extend_from_slice(data);
    let ih = sha1(&inner);
    inner.fill(0);

    let mut outer = [0u8; 84];
    for i in 0..64 {
        outer[i] = k[i] ^ 0x5c;
    }
    k.fill(0);
    outer[64..84].copy_from_slice(&ih);
    let res = sha1(&outer);
    outer.fill(0);
    res
}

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
