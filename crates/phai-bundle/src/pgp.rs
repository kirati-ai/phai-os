//! OpenPGP signatures over a text, from RFC 9580: what Debian and Ubuntu sign their lists of packages with (`InRelease`, a cleartext
//! signed message, 7). Only what is needed for that, and only what is safe today: version 4 signatures over text (type 0x01) or bytes
//! (0x00), RSA of 2,048 bits and more or Ed25519, with SHA-256, SHA-384 or SHA-512. Nothing is encrypted, no web of trust is walked.
//!
//! The keys are the ones this program carries (`keys/*.asc`, as Debian gives them out); a subkey in such a file is believed because the
//! file is ours, so its binding is not looked at again. Whose signature it is, is found by trying the keys, never by what it says of itself.
//!
//! What if: a text with something before or after what is signed (refused); a line that begins with a dash (undone as 7.1 says); a
//! signature with a demand this reader does not know, marked critical (refused, 5.2.3.7); a thousand signatures (the first 16 are looked at).

use phai_crypto::rsa::{Hash, PublicKey};
use phai_crypto::ed25519;

const BEGIN: &str = "-----BEGIN PGP SIGNED MESSAGE-----";
const SIGNATURE: &str = "-----BEGIN PGP SIGNATURE-----";
const END: &str = "-----END PGP SIGNATURE-----";
/// The most signatures looked at, and keys in one file.
const MOST: usize = 16;

/// A key that may have signed.
#[derive(Debug, Clone)]
pub enum Key {
    Rsa(PublicKey),
    Ed25519([u8; 32]),
}

/// One packet's kind and body (4.2), and what is after it.
fn packet(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    if tag & 0x80 == 0 {
        return None;
    }
    let big = |b: &[u8]| b.iter().fold(0usize, |n, &x| n << 8 | usize::from(x));
    let (kind, len, at) = if tag & 0x40 != 0 {
        let first = usize::from(*rest.first()?);
        match first {
            0..=191 => (tag & 0x3f, first, 1),
            192..=223 => (tag & 0x3f, ((first - 192) << 8) + usize::from(*rest.get(1)?) + 192, 2),
            255 => (tag & 0x3f, big(rest.get(1..5)?), 5),
            // a length in parts is for data alone, never for a signature or a key (4.2.1.4)
            _ => return None,
        }
    } else {
        let n = match tag & 3 {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => return None,
        };
        ((tag >> 2) & 0xf, big(rest.get(..n)?), n)
    };
    let body = rest.get(at..at.checked_add(len)?)?;
    Some((kind, body, &rest[at + len..]))
}

/// A number (3.2): its length in bits, then its bytes.
fn mpi(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let bits = usize::from(u16::from_be_bytes(b.get(..2)?.try_into().ok()?));
    let n = bits.div_ceil(8);
    Some((b.get(2..2 + n)?, &b[2 + n..]))
}

/// A number of 32 bytes at most, as 32 bytes.
fn thirty_two(b: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    out.get_mut(32usize.checked_sub(b.len())?..)?.copy_from_slice(b);
    Some(out)
}

/// What stands between the lines of an armoured block (6.2): its header lines passed over, its checksum too (it finds only accidents; the
/// signature finds all).
fn armoured(text: &str, begin: &str, end: &str) -> Option<Vec<u8>> {
    let inside = text.split_once(begin)?.1.split_once(end)?.0;
    let mut lines = inside.lines().skip(1).skip_while(|l| l.contains(':'));
    if !lines.next()?.trim().is_empty() {
        return None;
    }
    let (mut out, mut held, mut n) = (vec![], 0u32, 0);
    for c in lines.take_while(|l| !l.starts_with('=')).flat_map(str::bytes).filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((held >> n) as u8);
        }
    }
    Some(out)
}

/// The keys of a public key's file: the primary one and its subkeys (5.5.2), those that can sign here.
pub fn keys(asc: &str) -> Vec<Key> {
    let Some(all) = armoured(asc, "-----BEGIN PGP PUBLIC KEY BLOCK-----", "-----END PGP PUBLIC KEY BLOCK-----") else { return vec![] };
    let (mut left, mut out) = (&all[..], vec![]);
    while let Some((kind, body, rest)) = packet(left) {
        left = rest;
        if matches!(kind, 6 | 14) && out.len() < MOST {
            out.extend(key(body));
        }
    }
    out
}

fn key(b: &[u8]) -> Option<Key> {
    // Version 4, when it was made (4 bytes), what kind it is.
    if *b.first()? != 4 {
        return None;
    }
    match *b.get(5)? {
        1 | 3 => {
            let (n, rest) = mpi(b.get(6..)?)?;
            let (e, _) = mpi(rest)?;
            (n.len() >= 256).then(|| Key::Rsa(PublicKey { n: n.into(), e: e.into() }))
        }
        // The curve's name (Ed25519's, 9.2), then the point with 0x40 before it.
        22 => {
            let rest = b.get(6..)?.strip_prefix(&[9, 0x2B, 6, 1, 4, 1, 0xDA, 0x47, 0x0F, 1])?;
            Some(Key::Ed25519(mpi(rest)?.0.strip_prefix(&[0x40])?.try_into().ok()?))
        }
        27 => Some(Key::Ed25519(b.get(6..38)?.try_into().ok()?)),
        _ => None,
    }
}

/// Subpackets (5.2.3.7): false when one is broken, or is critical and not known here.
fn understood(mut b: &[u8]) -> bool {
    while let Some(&first) = b.first() {
        let (len, at): (usize, usize) = match first {
            0..=191 => (usize::from(first), 1),
            192..=254 => match b.get(1) {
                Some(&x) => (((usize::from(first) - 192) << 8) + usize::from(x) + 192, 2),
                None => return false,
            },
            255 => match b.get(1..5) {
                Some(n) => (n.iter().fold(0usize, |a, &x| a << 8 | usize::from(x)), 5),
                None => return false,
            },
        };
        let Some(body) = at.checked_add(len).and_then(|end| b.get(at..end)) else { return false };
        // when it was made (2), who by (16, 28, 33), and nothing else may be a must
        if body.first().is_none_or(|t| t & 0x80 != 0 && !matches!(t & 0x7f, 2 | 16 | 28 | 33)) {
            return false;
        }
        b = &b[at + len..];
    }
    true
}

/// Whether the signature packet `b` is one of `keys`' over `text`, whose lines end as 7.2 asks.
fn signed(b: &[u8], text: &[u8], keys: &[Key]) -> bool {
    let kind = |k: u8| match k {
        8 => Some(Hash::Sha256),
        9 => Some(Hash::Sha384),
        10 => Some(Hash::Sha512),
        // MD5, SHA-1 and what is not known
        _ => None,
    };
    // RSA: a number loses the zeros before it; the signature is as long as the key.
    let rsa = |sig: &[u8], hash: Hash, all: &[u8]| {
        let s = mpi(sig)?.0;
        Some(keys.iter().any(|k| match k {
            Key::Rsa(k) => k.n.len() >= s.len() && k.verify_pkcs1(hash, all, &[&vec![0; k.n.len() - s.len()][..], s].concat()),
            Key::Ed25519(_) => false,
        }))
    };
    let go = || -> Option<bool> {
        // Version 3 (RFC 4880, 5.2.2), which openSUSE signs its lists with: what is signed is the text, the signature's type and when it was made.
        if let [3, 5, 0 | 1, ..] = b {
            let (Some(hash), 1 | 3) = (kind(*b.get(16)?), *b.get(15)?) else { return Some(false) };
            let all = [text, &b[2..7]].concat();
            return if b.get(17..19)? == &hash.digest(&all)[..2] { rsa(b.get(19..)?, hash, &all) } else { Some(false) };
        }
        if *b.first()? != 4 || !matches!(*b.get(1)?, 0 | 1) {
            return Some(false);
        }
        let Some(hash) = kind(*b.get(3)?) else { return Some(false) };
        let two = |at: usize| Some(usize::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)));
        let end = 6 + two(4)?;
        if !understood(b.get(6..end)?) {
            return Some(false);
        }
        let after = end + 2 + two(end)?;
        let sig = b.get(after + 2..)?;
        // What is signed: the text, the packet up to its hashed part, and that part's length (5.2.4).
        let mut all = Vec::with_capacity(text.len() + end + 6);
        all.extend_from_slice(text);
        all.extend_from_slice(&b[..end]);
        all.extend_from_slice(&[4, 0xff]);
        all.extend_from_slice(&u32::try_from(end).ok()?.to_be_bytes());
        let digest = hash.digest(&all);
        if b.get(after..after + 2)? != &digest[..2] {
            return Some(false);
        }
        Some(match b[2] {
            1 | 3 => rsa(sig, hash, &all)?,
            kind @ (22 | 27) => {
                let mut s = [0; 64];
                if kind == 27 {
                    s.copy_from_slice(sig.get(..64)?);
                } else {
                    let (r, rest) = mpi(sig)?;
                    s[..32].copy_from_slice(&thirty_two(r)?);
                    s[32..].copy_from_slice(&thirty_two(mpi(rest)?.0)?);
                }
                keys.iter().any(|k| matches!(k, Key::Ed25519(k) if ed25519::verify(k, &digest, &s)))
            }
            _ => false,
        })
    };
    go().unwrap_or(false)
}

/// The text of a cleartext signed message (7), when one of `keys` signed it: without its dashes, its lines ending in a line feed.
pub fn text(message: &str, keys: &[Key]) -> Option<String> {
    // Nothing before it and nothing after: what a person reads there would look as signed as the rest.
    let rest = message.strip_prefix(BEGIN)?;
    let (head, body) = rest.trim_start_matches('\r').strip_prefix('\n')?.split_once("\n\n").or_else(|| rest.split_once("\r\n\r\n"))?;
    if !head.lines().all(|l| l.trim().is_empty() || l.starts_with("Hash: ")) {
        return None;
    }
    let at = body.find(&format!("\n{SIGNATURE}"))?;
    let (body, signature) = (&body[..at], &body[at + 1..]);
    if !signature.split_once(END)?.1.trim().is_empty() {
        return None;
    }
    let (mut plain, mut canon) = (String::with_capacity(body.len()), Vec::with_capacity(body.len() + body.len() / 32));
    for (i, line) in body.split('\n').enumerate() {
        let line = line.strip_prefix("- ").unwrap_or(line);
        // a line of dashes not marked so is the armour's, and has no place here
        if line.starts_with("-----") {
            return None;
        }
        let line = line.trim_end_matches([' ', '\t', '\r']);
        if i > 0 {
            canon.extend_from_slice(b"\r\n");
        }
        canon.extend_from_slice(line.as_bytes());
        plain.push_str(line);
        plain.push('\n');
    }
    one_of(signature, &canon, keys).then_some(plain)
}

/// Whether one of an armoured block's signatures is one of `keys`' over `of`.
fn one_of(signature: &str, of: &[u8], keys: &[Key]) -> bool {
    let sigs = armoured(signature, SIGNATURE, END).unwrap_or_default();
    let mut left = &sigs[..];
    for _ in 0..MOST {
        let Some((kind, b, rest)) = packet(left) else { break };
        if kind == 2 && signed(b, of, keys) {
            return true;
        }
        left = rest;
    }
    false
}

/// Whether `signature`, a file of its own (`repomd.xml.asc`), is one of `keys`' over the bytes `of`.
pub fn apart(of: &[u8], signature: &str, keys: &[Key]) -> bool {
    one_of(signature.trim(), of, keys)
}

/// SHA-256 as a list of packages writes it.
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

