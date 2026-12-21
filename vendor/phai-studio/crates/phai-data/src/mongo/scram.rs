//! SCRAM (RFC 5802) as MongoDB's authentication specification uses it: SCRAM-SHA-256 (RFC 7677)
//! with the password through SASLprep (RFC 4013), and SCRAM-SHA-1 with MongoDB's own password
//! digest (hex MD5 of `user:mongo:password`). Hashes, HMAC and PBKDF2 come from crates.

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mech {
    Sha1,
    Sha256,
}

impl Mech {
    pub fn name(self) -> &'static str {
        match self {
            Mech::Sha1 => "SCRAM-SHA-1",
            Mech::Sha256 => "SCRAM-SHA-256",
        }
    }
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn hmac(m: Mech, key: &[u8], data: &[u8]) -> Vec<u8> {
    match m {
        Mech::Sha1 => {
            let mut h = <Hmac<Sha1> as Mac>::new_from_slice(key).expect("any key length");
            h.update(data);
            h.finalize().into_bytes().to_vec()
        }
        Mech::Sha256 => {
            let mut h = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
            h.update(data);
            h.finalize().into_bytes().to_vec()
        }
    }
}

fn hash(m: Mech, data: &[u8]) -> Vec<u8> {
    match m {
        Mech::Sha1 => Sha1::digest(data).to_vec(),
        Mech::Sha256 => Sha256::digest(data).to_vec(),
    }
}

fn salted(m: Mech, password: &[u8], salt: &[u8], iters: u32) -> Result<Vec<u8>, String> {
    match m {
        Mech::Sha1 => {
            let mut out = [0u8; 20];
            pbkdf2::pbkdf2::<Hmac<Sha1>>(password, salt, iters, &mut out).map_err(|e| e.to_string())?;
            Ok(out.to_vec())
        }
        Mech::Sha256 => {
            let mut out = [0u8; 32];
            pbkdf2::pbkdf2::<Hmac<Sha256>>(password, salt, iters, &mut out).map_err(|e| e.to_string())?;
            Ok(out.to_vec())
        }
    }
}

/// The password as the mechanism hashes it: SCRAM-SHA-1's is MongoDB's digest, SCRAM-SHA-256's
/// the password through SASLprep.
pub fn prepared_password(m: Mech, user: &str, password: &str) -> Result<String, String> {
    match m {
        Mech::Sha1 => Ok(format!("{:x}", md5::Md5::digest(format!("{user}:mongo:{password}").as_bytes()))),
        Mech::Sha256 => saslprep(password),
    }
}

/// `n=<user>,r=<nonce>`: the user's `=` and `,` written as SCRAM asks.
pub fn client_first_bare(user: &str, nonce: &str) -> String {
    format!("n={},r={nonce}", user.replace('=', "=3D").replace(',', "=2C"))
}

pub fn new_nonce() -> String {
    use rand::RngCore;
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    b64(&raw)
}

/// The client's final message for `server_first`, and the server signature its own final
/// message must carry.
pub fn client_final(m: Mech, prepared: &str, bare: &str, server_first: &str, client_nonce: &str) -> Result<(String, Vec<u8>), String> {
    let mut nonce = "";
    let mut salt = Vec::new();
    let mut iters = 0u32;
    for part in server_first.split(',') {
        if let Some(v) = part.strip_prefix("r=") {
            nonce = v;
        } else if let Some(v) = part.strip_prefix("s=") {
            salt = base64::engine::general_purpose::STANDARD.decode(v).map_err(|e| e.to_string())?;
        } else if let Some(v) = part.strip_prefix("i=") {
            iters = v.parse().map_err(|_| "bad iteration count".to_string())?;
        } else if part.starts_with("m=") {
            return Err("the server's SCRAM asks for an extension Phai does not know".into());
        }
    }
    if !nonce.starts_with(client_nonce) || nonce.len() == client_nonce.len() {
        return Err("the server's SCRAM nonce does not fit".into());
    }
    if iters < 4096 {
        return Err("the server's SCRAM iteration count is too low".into());
    }
    let salted = salted(m, prepared.as_bytes(), &salt, iters)?;
    let client_key = hmac(m, &salted, b"Client Key");
    let stored = hash(m, &client_key);
    let without_proof = format!("c=biws,r={nonce}");
    let auth = format!("{bare},{server_first},{without_proof}");
    let sig = hmac(m, &stored, auth.as_bytes());
    let proof: Vec<u8> = client_key.iter().zip(sig.iter()).map(|(a, b)| a ^ b).collect();
    let server_key = hmac(m, &salted, b"Server Key");
    let server_sig = hmac(m, &server_key, auth.as_bytes());
    Ok((format!("{without_proof},p={}", b64(&proof)), server_sig))
}

/// Checks the server's final message: `v=<its signature>`, or `e=<why it refused>`.
pub fn check_server_final(server_final: &str, want: &[u8]) -> Result<(), String> {
    for part in server_final.split(',') {
        if let Some(e) = part.strip_prefix("e=") {
            return Err(format!("the server refused the login: {e}"));
        }
        if let Some(v) = part.strip_prefix("v=") {
            return if v.trim() == b64(want) { Ok(()) } else { Err("the server's SCRAM signature is wrong".into()) };
        }
    }
    Err("the server's SCRAM answer has no signature".into())
}

// ---- SASLprep (RFC 4013, a profile of stringprep, RFC 3454) ----
//
// Spaces mapped to U+0020, the characters mapped to nothing removed, the prohibited ones refused,
// and the bidirectional rule. Normalization (NFKC) is done for the compatibility characters a
// person is likely to type (full-width forms, Thai and Lao SARA AM, a few letters); a password
// in other characters that NFKC would change may not match what the server stored.

fn is_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200B}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn mapped_to_nothing(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{034F}' | '\u{1806}' | '\u{180B}'..='\u{180D}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

fn prohibited(c: char) -> bool {
    let n = c as u32;
    n < 0x20
        || n == 0x7F
        || (0x80..=0x9F).contains(&n)
        || matches!(n, 0x06DD | 0x070F | 0x180E | 0x200E | 0x200F | 0x2028 | 0x2029 | 0x2061..=0x2063 | 0x206A..=0x206F | 0xFFF9..=0xFFFD | 0x1D173..=0x1D17A | 0x0340 | 0x0341 | 0x202A..=0x202E | 0x2FF0..=0x2FFB | 0xE0001 | 0xE0020..=0xE007F)
        || (0xE000..=0xF8FF).contains(&n)
        || (0xF0000..=0xFFFFD).contains(&n)
        || (0x100000..=0x10FFFD).contains(&n)
        || (0xFDD0..=0xFDEF).contains(&n)
        || (n & 0xFFFE) == 0xFFFE
}

fn rand_al(c: char) -> bool {
    matches!(c as u32, 0x05BE | 0x05C0 | 0x05C3 | 0x05D0..=0x05F4 | 0x061B | 0x061F | 0x0621..=0x064A | 0x066D..=0x06D5 | 0x06E5 | 0x06E6 | 0x06FA..=0x06FE | 0x0700..=0x074A | 0x0780..=0x07B1 | 0x200F | 0xFB1D..=0xFDFC | 0xFE70..=0xFEFC)
}

/// NFKC for the compatibility characters people type; the rest as it is.
fn compatibility(c: char, out: &mut String) {
    let n = c as u32;
    match n {
        0xFF01..=0xFF5E => out.push(char::from_u32(n - 0xFEE0).unwrap_or(c)),
        0x0E33 => out.push_str("\u{0E4D}\u{0E32}"),
        0x0EB3 => out.push_str("\u{0ECD}\u{0EB2}"),
        0x00AA => out.push('a'),
        0x00BA => out.push('o'),
        0x00B2 => out.push('2'),
        0x00B3 => out.push('3'),
        0x00B9 => out.push('1'),
        0x2160..=0x216F => {
            const ROMAN: [&str; 16] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII", "L", "C", "D", "M"];
            out.push_str(ROMAN[(n - 0x2160) as usize]);
        }
        0x2170..=0x217F => {
            const ROMAN: [&str; 16] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "l", "c", "d", "m"];
            out.push_str(ROMAN[(n - 0x2170) as usize]);
        }
        0xFB00 => out.push_str("ff"),
        0xFB01 => out.push_str("fi"),
        0xFB02 => out.push_str("fl"),
        _ => out.push(c),
    }
}

pub fn saslprep(s: &str) -> Result<String, String> {
    if s.bytes().all(|b| (0x20..0x7F).contains(&b)) {
        return Ok(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if is_space(c) {
            out.push(' ');
        } else if !mapped_to_nothing(c) {
            compatibility(c, &mut out);
        }
    }
    if let Some(c) = out.chars().find(|c| prohibited(*c)) {
        return Err(format!("the password has a character SASLprep forbids (U+{:04X})", c as u32));
    }
    if out.chars().any(rand_al) {
        let first = out.chars().next().is_some_and(rand_al);
        let last = out.chars().last().is_some_and(rand_al);
        let left_to_right = out.chars().any(|c| c.is_alphabetic() && !rand_al(c));
        if !first || !last || left_to_right {
            return Err("the password mixes right-to-left letters as SASLprep forbids".into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7677's example exchange (SCRAM-SHA-256): user `user`, password `pencil`.
    #[test]
    fn sha256_matches_rfc_7677() {
        let bare = client_first_bare("user", "rOprNGfwEbeRWgbNEkqO");
        assert_eq!(bare, "n=user,r=rOprNGfwEbeRWgbNEkqO");
        let server_first = "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";
        let p = prepared_password(Mech::Sha256, "user", "pencil").unwrap();
        let (fin, sig) = client_final(Mech::Sha256, &p, &bare, server_first, "rOprNGfwEbeRWgbNEkqO").unwrap();
        assert_eq!(fin, "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ=");
        check_server_final("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=", &sig).unwrap();
        assert!(check_server_final("v=AAAA", &sig).is_err());
        assert!(check_server_final("e=invalid-proof", &sig).is_err());
    }

    /// RFC 5802's example exchange (SCRAM-SHA-1, the password as it is).
    #[test]
    fn sha1_matches_rfc_5802() {
        let bare = client_first_bare("user", "fyko+d2lbbFgONRv9qkxdawL");
        let server_first = "r=fyko+d2lbbFgONRv9qkxdawL3rfcNHYJY1ZVvWVs7j,s=QSXCR+Q6sek8bf92,i=4096";
        let (fin, sig) = client_final(Mech::Sha1, "pencil", &bare, server_first, "fyko+d2lbbFgONRv9qkxdawL").unwrap();
        assert_eq!(fin, "c=biws,r=fyko+d2lbbFgONRv9qkxdawL3rfcNHYJY1ZVvWVs7j,p=v0X8v3Bz2T0CJGbJQyF0X+HI4Ts=");
        check_server_final("v=rmF9pqV8S7suAoZWja4dJRkFsKQ=", &sig).unwrap();
    }

    /// MongoDB's authentication specification's SCRAM-SHA-1 conversation: user `user`, password
    /// `pencil` through MongoDB's digest.
    #[test]
    fn sha1_matches_mongodb_spec() {
        let p = prepared_password(Mech::Sha1, "user", "pencil").unwrap();
        assert_eq!(p, "1c33006ec1ffd90f9cadcbcc0e118200");
        let bare = client_first_bare("user", "fyko+d2lbbFgONRv9qkxdawL");
        let server_first = "r=fyko+d2lbbFgONRv9qkxdawLHo+Vgk7qvUOKUwuWLIWg4l/9SraGMHEE,s=rQ9ZY3MntBeuP3E1TDVC4w==,i=10000";
        let (fin, sig) = client_final(Mech::Sha1, &p, &bare, server_first, "fyko+d2lbbFgONRv9qkxdawL").unwrap();
        assert_eq!(fin, "c=biws,r=fyko+d2lbbFgONRv9qkxdawLHo+Vgk7qvUOKUwuWLIWg4l/9SraGMHEE,p=MC2T8BvbmWRckDw8oWl5IVghwCY=");
        check_server_final("v=UMWeI25JD1yNYZRMpZ4VHvhZ9e0=", &sig).unwrap();
    }

    #[test]
    fn scram_refuses_what_does_not_fit() {
        let bare = client_first_bare("u", "abc");
        assert!(client_final(Mech::Sha256, "p", &bare, "r=xyz,s=AAAA,i=4096", "abc").is_err());
        assert!(client_final(Mech::Sha256, "p", &bare, "r=abcdef,s=AAAA,i=1000", "abc").is_err());
        assert_eq!(client_first_bare("a=b,c", "n"), "n=a=3Db=2Cc,r=n");
    }

    /// RFC 4013's examples, and Thai.
    #[test]
    fn saslprep_as_rfc_4013() {
        assert_eq!(saslprep("I\u{00AD}X").unwrap(), "IX");
        assert_eq!(saslprep("user").unwrap(), "user");
        assert_eq!(saslprep("USER").unwrap(), "USER");
        assert_eq!(saslprep("\u{00AA}").unwrap(), "a");
        assert_eq!(saslprep("\u{2168}").unwrap(), "IX");
        assert!(saslprep("\u{0007}").is_err());
        assert!(saslprep("\u{0627}\u{0031}").is_err());
        assert_eq!(saslprep("a\u{2000}b").unwrap(), "a b");
        assert_eq!(saslprep("ไผ่สีสุก").unwrap(), "ไผ่สีสุก");
        assert_eq!(saslprep("น้ำ").unwrap(), "น\u{0E49}\u{0E4D}\u{0E32}");
        assert_eq!(saslprep("ｐａｓｓ").unwrap(), "pass");
    }
}
