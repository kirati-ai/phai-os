//! Recovery codes for a lost phone (docs/phai-security-draft.md, ห0): ten a person, each used once, written on paper; the
//! machine keeps only their Argon2id tags (RFC 9106), one salt a person, so a check costs one run whoever's code it is.
//!
//! A code is eight letters of 32 (40 bits), `K7QM-4XNP`: digits and capitals without I, L, O, U, which read as others
//! on paper. Typed small, with spaces, without the dash, or with O for 0 and I or L for 1, it is the same code.

use phai_crypto::argon2::{self, Kind, Params};
use phai_crypto::otp::{base32, from_base32};

/// Crockford's base 32: no I, L, O, U.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// How many codes a person has.
pub const MANY: usize = 10;
/// 19 MiB, two passes: OWASP's least for Argon2id, on a machine of 512 MB too.
const COST: Params = Params { kind: Kind::Id, time: 2, memory_kib: 19 << 10, lanes: 1, out_len: 32 };

/// Ten codes from at least 80 random bytes (five bits of each: no code likelier than another), no two the same.
pub fn codes(rnd: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in rnd.chunks_exact(8) {
        let s: String = c.iter().map(|b| LETTERS[(b & 31) as usize] as char).collect();
        let s = format!("{}-{}", &s[..4], &s[4..]);
        if out.len() < MANY && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// `typed` as the eight letters of a code; None when it cannot be one.
pub fn plain(typed: &str) -> Option<String> {
    let mut out = String::new();
    for c in typed.chars().filter(|c| !matches!(c, ' ' | '-' | '\u{a0}')) {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if out.len() == 8 || !c.is_ascii() || !LETTERS.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == 8).then_some(out)
}

/// The tag kept for a code (None: not a code, or no memory for it).
pub fn tag(code: &str, salt: &[u8; 16]) -> Option<Vec<u8>> {
    argon2::hash(&COST, plain(code)?.as_bytes(), salt, &[], b"phai recovery code", COST.memory_kib).ok()
}

/// A person's recovery codes as the machine keeps them: the salt, and the tag of each code not used yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spares {
    pub salt: [u8; 16],
    pub tags: Vec<Vec<u8>>,
}

impl Spares {
    /// The tags of `codes` (about a third of a second for ten): None when one is no code or there is no memory.
    pub fn of(codes: &[String], salt: [u8; 16]) -> Option<Spares> {
        Some(Spares { salt, tags: codes.iter().map(|c| tag(c, &salt)).collect::<Option<_>>()? })
    }

    /// Which tag the typed code is: every one compared, the same work wherever it is.
    pub fn find(&self, typed: &str) -> Option<usize> {
        let t = tag(typed, &self.salt)?;
        let mut found = None;
        for (i, k) in self.tags.iter().enumerate() {
            let same = k.len() == t.len() && k.iter().zip(&t).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
            if same && found.is_none() {
                found = Some(i);
            }
        }
        found
    }

    /// `SALT TAG TAG...` in base32: one line of words.
    pub fn text(&self) -> String {
        let mut out = base32(&self.salt);
        for t in &self.tags {
            out.push(' ');
            out += &base32(t);
        }
        out
    }

    /// Read back from [`Spares::text`]: at most ten tags of 32 bytes, or it is none.
    pub fn parse(text: &str) -> Option<Spares> {
        let mut words = text.split_ascii_whitespace();
        let salt = from_base32(words.next()?)?.try_into().ok()?;
        let tags = words.map(|w| from_base32(w).filter(|t| t.len() == COST.out_len as usize)).take(MANY + 1).collect::<Option<Vec<_>>>()?;
        (tags.len() <= MANY).then_some(Spares { salt, tags })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_made_typed_and_found_once() {
        let rnd: Vec<u8> = (0..100u8).map(|i| phai_crypto::md::hmac_sha1(b"spare", &[i])[0]).collect();
        let c = codes(&rnd);
        assert_eq!(c.len(), MANY);
        assert!(c.iter().all(|c| c.len() == 9 && c.as_bytes()[4] == b'-' && !c.contains(['I', 'L', 'O', 'U'])), "{c:?}");
        // the same bytes over and over: never the same code twice, so fewer of them
        assert_eq!(codes(&[7u8; 100]).len(), 1);
        assert_eq!(plain(" k7qm 4xnp"), Some("K7QM4XNP".into()));
        assert_eq!(plain("oil0-1234"), Some("01101234".into()));
        for bad in ["", "K7QM", "K7QM-4XNPP", "K7QM-4XNU", "ไผ่", "K7QM_4XNP"] {
            assert_eq!(plain(bad), None, "{bad}");
        }
        let kept = Spares::of(&c[..2], [9u8; 16]).unwrap();
        assert_eq!(kept.find(&c[1].to_lowercase().replace('-', " ")), Some(1));
        assert_eq!(kept.find(&c[2]), None);
        assert_eq!(Spares { salt: [8; 16], ..kept.clone() }.find(&c[0]), None, "another person's salt");
        assert_eq!(kept.find("no"), None);
        // the line it is kept in, and lines that are none
        let line = kept.text();
        assert!(!line.contains(&plain(&c[0]).unwrap()), "never the code itself");
        assert_eq!(Spares::parse(&line), Some(kept.clone()));
        assert_eq!(Spares::parse(&base32(&kept.salt)).map(|s| s.tags.len()), Some(0), "all of them used");
        let long = format!("{line}{}", format!(" {}", base32(&kept.tags[0])).repeat(9));
        for bad in ["", "AAAA", "x y", &format!("{line} AAAA"), &long] {
            assert_eq!(Spares::parse(bad), None, "{bad}");
        }
    }
}
