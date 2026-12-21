//! authorized_keys (sshd(8) "AUTHORIZED_KEYS FILE FORMAT"): its keys listed, a public key checked
//! before it goes in, added, taken away. Lifted from phai-keys' store.rs (กุญแจ SSH ไผ่) on
//! 2026-12-21 so the SSH access of แผงควบคุม and the Server's pages (`access`) use the same code,
//! and grown there: ECDSA keys (P-256, P-384), a stricter check for keys that let someone in as
//! root ([`Rules::ROOT`]: RSA of 3072 bits or more, at most [`Rules::ROOT`]'s keys), a key taken
//! away by its fingerprint, and each refusal in Thai and English.
//!
//! What if...
//! - the file holds lines Phai does not know (options, other kinds, comments): kept as they are,
//!   listed as what they are; only the line asked for is taken away;
//! - a pasted or read key is wrong (cut short, two keys, a private key, another kind, the kind
//!   inside not the kind outside, a point not on its curve, RSA too short, megabytes of text):
//!   refused with why;
//! - the same key twice: refused, it is there already;
//! - its name holds a new line or an option (`from="..."`): control characters taken out, so the
//!   key stays one line and its name is never read as an option; at most [`NAME_MAX`] characters.

use crate::keys::{base64_decode, base64_encode, fingerprint_of, UserKey, KINDS};


/// One key of an authorized_keys file, as it is listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Its line in the file (counted from 0), to take it away by.
    pub line: usize,
    /// ssh-ed25519, ssh-rsa, ecdsa-sha2-nistp256, or what the line says.
    pub kind: String,
    /// Its name: the line's comment (OpenSSH writes user@host there).
    pub name: String,
    /// SHA256:... as `ssh-keygen -l` shows it; empty when the key cannot be read.
    pub fingerprint: String,
    /// Whether phai-ssh lets it in: a kind it knows, readable, no options before it.
    pub works: bool,
}

/// The kind in words people read.
pub fn kind_words(kind: &str) -> &str {
    match kind {
        "ssh-ed25519" => "Ed25519",
        "ssh-rsa" => "RSA",
        k if k.starts_with("ecdsa-") => "ECDSA",
        k => k,
    }
}

/// The longest text read as one public key (an RSA key of 16384 bits is about 2.8 KB).
pub const PASTED_MAX: usize = 16 * 1024;

/// The longest name kept with a key, in characters.
pub const NAME_MAX: usize = 100;

/// The keys of an authorized_keys file's text, each line that holds one.
pub fn list(text: &str) -> Vec<Key> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(i, l)| {
            let words: Vec<&str> = l.split_whitespace().collect();
            // options come first when the first word is not a kind (from="...",no-pty ssh-ed25519 AAAA...)
            let at = words.iter().position(|w| w.starts_with("ssh-") || w.starts_with("ecdsa-") || w.starts_with("sk-")).unwrap_or(0);
            let kind = words.get(at).copied().unwrap_or("").to_string();
            let blob = words.get(at + 1).and_then(|b| base64_decode(b));
            let name = words.get(at + 2..).map(|w| w.join(" ")).unwrap_or_default();
            let readable = blob.as_ref().is_some_and(|b| UserKey::from_blob(b).is_some() && inner_kind(b) == Some(kind.as_bytes()));
            Key { line: i, works: at == 0 && KINDS.contains(&kind.as_str()) && readable, fingerprint: blob.map(|b| fingerprint_of(&b)).unwrap_or_default(), kind, name }
        })
        .collect()
}

/// The type named inside a key's blob (its first string).
fn inner_kind(blob: &[u8]) -> Option<&[u8]> {
    let n = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    blob.get(4..4usize.checked_add(n)?)
}

/// Why a key was not let in (or not found).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A private key was given: it must never leave its owner.
    Private,
    Empty,
    /// More than one key at once.
    Several,
    /// Not a kind phai-ssh takes.
    Kind,
    /// Cut short, damaged, or its kind inside is another.
    Unreadable,
    /// RSA shorter than the rules allow.
    RsaShort,
    /// Far longer than a public key.
    TooLong,
    /// The same key is there already.
    Already,
    /// The most keys the rules allow are there already.
    Full,
    /// No key with that fingerprint.
    NotFound,
}

impl Refused {
    pub fn th(self) -> &'static str {
        match self {
            Refused::Private => "นี่เป็นกุญแจส่วนตัว ห้ามส่งให้ใคร ให้ใช้กุญแจสาธารณะ (ไฟล์ .pub) แทน",
            Refused::Empty => "ยังไม่ได้วางกุญแจ",
            Refused::Several => "ใส่กุญแจทีละอัน (หนึ่งบรรทัด)",
            Refused::Kind => "รับกุญแจชนิด ssh-ed25519, ecdsa-sha2-nistp256/384 และ ssh-rsa กุญแจควรขึ้นต้นด้วยคำใดคำหนึ่งนี้",
            Refused::Unreadable => "กุญแจนี้อ่านไม่ได้ อาจคัดลอกมาไม่หมด ลองคัดลอกใหม่ทั้งบรรทัด",
            Refused::RsaShort => "กุญแจ RSA นี้สั้นเกินไป ต้องยาว 3072 บิตขึ้นไป (หรือใช้ Ed25519)",
            Refused::TooLong => "ไฟล์นี้ยาวเกินกว่าจะเป็นกุญแจสาธารณะ",
            Refused::Already => "มีกุญแจนี้อยู่แล้ว",
            Refused::Full => "มีกุญแจครบ 16 อันแล้ว เอาอันที่ไม่ใช้ออกก่อน",
            Refused::NotFound => "ไม่พบกุญแจนี้ อาจถูกเอาออกไปแล้ว",
        }
    }

    pub fn en(self) -> &'static str {
        match self {
            Refused::Private => "This is a private key: never give it to anyone. Use the public key (the .pub file) instead",
            Refused::Empty => "No key given",
            Refused::Several => "One key at a time (one line)",
            Refused::Kind => "Keys of kind ssh-ed25519, ecdsa-sha2-nistp256/384 and ssh-rsa are taken",
            Refused::Unreadable => "This key cannot be read: it may be cut short",
            Refused::RsaShort => "This RSA key is too short: 3072 bits or more (or use Ed25519)",
            Refused::TooLong => "This file is far too long to be a public key",
            Refused::Already => "This key is there already",
            Refused::Full => "16 keys are there already: take one away first",
            Refused::NotFound => "No such key: it may have been taken away already",
        }
    }
}

/// What a key must be to go in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// The shortest RSA key, in bits.
    pub min_rsa_bits: usize,
    /// The most keys the file may hold (None: no limit).
    pub max_keys: Option<usize>,
}

impl Rules {
    /// A person's own authorized_keys (กุญแจ SSH ไผ่): what phai-ssh lets in.
    pub const PERSON: Rules = Rules { min_rsa_bits: 2048, max_keys: None };
    /// root's, through SSH access: RSA of 3072 bits or more, at most 16 keys.
    pub const ROOT: Rules = Rules { min_rsa_bits: 3072, max_keys: Some(16) };
}

/// A public key checked: its kind, blob and name, or why it cannot be let in.
pub fn check_with(pasted: &str, rules: Rules) -> Result<(String, Vec<u8>, String), Refused> {
    if pasted.len() > PASTED_MAX {
        return Err(Refused::TooLong);
    }
    let text = pasted.trim();
    if text.contains("PRIVATE KEY") || text.contains("PuTTY-User-Key-File") {
        return Err(Refused::Private);
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() != 1 {
        return Err(if lines.is_empty() { Refused::Empty } else { Refused::Several });
    }
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    let kind = words[0];
    if !KINDS.contains(&kind) {
        return Err(Refused::Kind);
    }
    let blob = words.get(1).and_then(|b| base64_decode(b)).ok_or(Refused::Unreadable)?;
    // the kind in the line must be the kind inside the key, and the key must be one
    if inner_kind(&blob) != Some(kind.as_bytes()) || !crate::keys::blob_is_whole(&blob) {
        return Err(Refused::Unreadable);
    }
    match UserKey::from_blob(&blob) {
        None => return Err(Refused::Unreadable),
        Some(UserKey::Rsa(k)) => {
            let bits = k.n.first().map_or(0, |top| k.n.len() * 8 - top.leading_zeros() as usize);
            if bits < rules.min_rsa_bits {
                return Err(Refused::RsaShort);
            }
        }
        Some(_) => {}
    }
    // the blob as base64 again must be what was given: nothing hidden after its padding
    if base64_encode(&blob).trim_end_matches('=') != words[1].trim_end_matches('=') {
        return Err(Refused::Unreadable);
    }
    Ok((kind.to_string(), blob, clean_name(&words[2..].join(" "))))
}

/// A name that keeps to its line: no control characters, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect::<String>().trim().to_string()
}

/// [`check_with`] under [`Rules::PERSON`], said in Thai.
pub fn check(pasted: &str) -> Result<(String, Vec<u8>, String), &'static str> {
    check_with(pasted, Rules::PERSON).map_err(Refused::th)
}

/// `text` with the key added at its end, named `name` when the key has no name; or why not.
pub fn add_with(text: &str, pasted: &str, name: &str, rules: Rules) -> Result<String, Refused> {
    let (kind, blob, own) = check_with(pasted, rules)?;
    let fp = fingerprint_of(&blob);
    let keys = list(text);
    if keys.iter().any(|k| k.fingerprint == fp) {
        return Err(Refused::Already);
    }
    if rules.max_keys.is_some_and(|m| keys.len() >= m) {
        return Err(Refused::Full);
    }
    let name = clean_name(if own.is_empty() { name } else { &own });
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("{kind} {}{}{}\n", base64_encode(&blob), if name.is_empty() { "" } else { " " }, name));
    Ok(out)
}

/// [`add_with`] under [`Rules::PERSON`], said in Thai.
pub fn add(text: &str, pasted: &str, name: &str) -> Result<String, &'static str> {
    add_with(text, pasted, name, Rules::PERSON).map_err(Refused::th)
}

/// `text` without line `line` (counted from 0); the others as they were.
pub fn remove(text: &str, line: usize) -> String {
    let mut out: String = text.lines().enumerate().filter(|(i, _)| *i != line).map(|(_, l)| format!("{l}\n")).collect();
    if out.trim().is_empty() {
        out.clear();
    }
    out
}

/// `text` without the key whose fingerprint is `fingerprint` (every line holding it), and that
/// key as it was listed; NotFound when no line holds it.
pub fn remove_fingerprint(text: &str, fingerprint: &str) -> Result<(String, Key), Refused> {
    let keys = list(text);
    let gone: Vec<&Key> = keys.iter().filter(|k| !k.fingerprint.is_empty() && k.fingerprint == fingerprint).collect();
    let Some(first) = gone.first().map(|k| (*k).clone()) else { return Err(Refused::NotFound) };
    let lines: Vec<usize> = gone.iter().map(|k| k.line).collect();
    let mut out: String = text.lines().enumerate().filter(|(i, _)| !lines.contains(i)).map(|(_, l)| format!("{l}\n")).collect();
    if out.trim().is_empty() {
        out.clear();
    }
    Ok((out, first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::HostKey;
    use crate::wire::Writer;

    fn ed(seed: u8) -> String {
        base64_encode(&HostKey::from_seed([seed; 32]).blob())
    }

    #[test]
    fn keys_added_listed_and_taken_away() {
        let a = format!("ssh-ed25519 {} somchai@laptop", ed(1));
        let b = format!("ssh-ed25519 {}", ed(2));
        let text = format!("# kept\nno-pty {a}\necdsa-sha2-nistp256 AAAA odd\n");
        let t = add(&text, &format!("  {a}\n"), "").unwrap_err();
        assert_eq!(t, "มีกุญแจนี้อยู่แล้ว", "the same key with options is the same key");
        let t = add("# kept\necdsa-sha2-nistp256 AAAA odd\n", &a, "").unwrap();
        let keys = list(&t);
        assert_eq!(keys.len(), 2, "{keys:?}");
        assert!(!keys[0].works && keys[0].kind == "ecdsa-sha2-nistp256");
        assert!(keys[1].works && keys[1].name == "somchai@laptop" && keys[1].fingerprint.starts_with("SHA256:"));
        assert!(!list(&format!("no-pty {a}"))[0].works, "options before it: phai-ssh does not let it in");
        // a key with no name takes the one given; a new line in a name stays out
        let t = add(&t, &b, "โน้ตบุ๊ก\nfrom=\"x\"").unwrap();
        assert_eq!(list(&t).last().unwrap().name, "โน้ตบุ๊กfrom=\"x\"");
        assert_eq!(t.lines().count(), 4);
        // taken away: only that line
        let t2 = remove(&t, 2);
        assert!(t2.starts_with("# kept\necdsa") && !t2.contains("somchai@laptop"), "{t2}");
        assert_eq!(remove("x\n", 0), "");
        // by fingerprint
        let fp = list(&t)[2].fingerprint.clone();
        let (t3, gone) = remove_fingerprint(&t, &fp).unwrap();
        assert_eq!(gone.name, "โน้ตบุ๊กfrom=\"x\"");
        assert_eq!(list(&t3).len(), 2);
        assert_eq!(remove_fingerprint(&t3, &fp).unwrap_err(), Refused::NotFound);
        assert_eq!(remove_fingerprint(&t3, "").unwrap_err(), Refused::NotFound, "an unreadable line has no fingerprint to match");
    }

    #[test]
    fn what_cannot_be_let_in_says_why() {
        let good = ed(3);
        assert!(check("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n").unwrap_err().contains("กุญแจส่วนตัว"));
        assert_eq!(check_with("PuTTY-User-Key-File-3: ssh-ed25519\n", Rules::ROOT), Err(Refused::Private));
        assert_eq!(check("").unwrap_err(), "ยังไม่ได้วางกุญแจ");
        assert!(check(&format!("ssh-ed25519 {good}\nssh-ed25519 {good}")).unwrap_err().contains("ทีละอัน"));
        assert_eq!(check_with(&format!("ssh-dss {good}"), Rules::ROOT), Err(Refused::Kind));
        assert_eq!(check_with(&format!("ecdsa-sha2-nistp521 {good}"), Rules::ROOT), Err(Refused::Kind), "no P-521 in phai-crypto");
        assert_eq!(check_with(&format!("ecdsa-sha2-nistp256 {good}"), Rules::ROOT), Err(Refused::Unreadable), "the kind inside is another");
        assert!(check(&format!("ssh-ed25519 {}", &good[..20])).is_err(), "cut short");
        assert!(check(&format!("ssh-rsa {good}")).unwrap_err().contains("อ่านไม่ได้"));
        assert!(check("ssh-ed25519 !!!").is_err());
        assert_eq!(check(&format!("ssh-ed25519 {good} a b")).unwrap().2, "a b");
        assert_eq!(check_with(&"x".repeat(PASTED_MAX + 1), Rules::ROOT), Err(Refused::TooLong));
        // bytes hidden after the key's own: the blob is longer than its parts
        let mut blob = HostKey::from_seed([3; 32]).blob();
        blob.extend_from_slice(b"more");
        assert_eq!(check_with(&format!("ssh-ed25519 {}", base64_encode(&blob)), Rules::ROOT), Err(Refused::Unreadable));
        // a long name is cut, its control characters gone
        let long = format!("ssh-ed25519 {good} {}", "ก".repeat(300));
        assert_eq!(check(&long).unwrap().2.chars().count(), NAME_MAX);
        // every refusal says itself in both languages
        for r in [Refused::Private, Refused::Empty, Refused::Several, Refused::Kind, Refused::Unreadable, Refused::RsaShort, Refused::TooLong, Refused::Already, Refused::Full, Refused::NotFound] {
            assert!(!r.th().is_empty() && !r.en().is_empty() && r.en().is_ascii());
        }
    }

    fn rsa_line(bits: usize) -> String {
        let mut n = vec![0xffu8; bits / 8];
        n[0] = 0xc1;
        let mut w = Writer::default();
        w.text("ssh-rsa").string(&[1, 0, 1]).string(&{
            let mut v = vec![0u8];
            v.extend_from_slice(&n);
            v
        });
        format!("ssh-rsa {} rsa@test", base64_encode(&w.0))
    }

    #[test]
    fn root_takes_rsa_of_3072_bits_or_more_and_sixteen_keys() {
        assert_eq!(check_with(&rsa_line(2048), Rules::ROOT), Err(Refused::RsaShort));
        assert!(check_with(&rsa_line(2048), Rules::PERSON).is_ok(), "a person's own keys: what phai-ssh lets in");
        assert!(check_with(&rsa_line(3072), Rules::ROOT).is_ok());
        assert!(check_with(&rsa_line(4096), Rules::ROOT).is_ok());
        let mut t = String::new();
        for i in 0..16u8 {
            t = add_with(&t, &format!("ssh-ed25519 {}", ed(i + 10)), &format!("k{i}"), Rules::ROOT).unwrap();
        }
        assert_eq!(list(&t).len(), 16);
        assert_eq!(add_with(&t, &format!("ssh-ed25519 {}", ed(99)), "", Rules::ROOT), Err(Refused::Full), "the 17th");
        assert_eq!(add_with(&t, &format!("ssh-ed25519 {}", ed(10)), "", Rules::ROOT), Err(Refused::Already));
        let fp = list(&t)[0].fingerprint.clone();
        let (t, _) = remove_fingerprint(&t, &fp).unwrap();
        assert!(add_with(&t, &format!("ssh-ed25519 {}", ed(99)), "", Rules::ROOT).is_ok(), "room again after one was taken away");
    }

    /// ECDSA keys: a point on P-256 (7 x G, from phai-crypto) taken, one off the curve refused, the
    /// curve's name inside checked, and a signature checked as phai-ssh checks a login.
    #[test]
    fn ecdsa_keys() {
        let mut secret = [0u8; 32];
        secret[31] = 7;
        let q = phai_crypto::p256::public_key(&secret).unwrap();
        let blob = |curve: &str, q: &[u8]| {
            let mut w = Writer::default();
            w.text("ecdsa-sha2-nistp256").text(curve).string(q);
            base64_encode(&w.0)
        };
        let line = format!("ecdsa-sha2-nistp256 {} me@pc", blob("nistp256", &q));
        let (kind, _, name) = check_with(&line, Rules::ROOT).unwrap();
        assert_eq!((kind.as_str(), name.as_str()), ("ecdsa-sha2-nistp256", "me@pc"));
        assert!(list(&line)[0].works);
        let mut off = q;
        off[64] ^= 1;
        assert_eq!(check_with(&format!("ecdsa-sha2-nistp256 {}", blob("nistp256", &off)), Rules::ROOT), Err(Refused::Unreadable), "not on the curve");
        assert_eq!(check_with(&format!("ecdsa-sha2-nistp256 {}", blob("nistp384", &q)), Rules::ROOT), Err(Refused::Unreadable), "another curve's name inside");
        // and phai-ssh checks its signatures (RFC 5656 3.1.2)
        let key = UserKey::from_blob(&crate::keys::base64_decode(&blob("nistp256", &q)).unwrap()).unwrap();
        let msg = b"session and request";
        let (r, s) = phai_crypto::p256::sign(&secret, &phai_crypto::Sha256::digest(msg)).unwrap();
        let mut inner = Writer::default();
        inner.mpint(&r).mpint(&s);
        let mut sig = Writer::default();
        sig.text("ecdsa-sha2-nistp256").string(&inner.0);
        assert!(key.verify("ecdsa-sha2-nistp256", msg, &sig.0));
        assert!(!key.verify("ecdsa-sha2-nistp256", b"another", &sig.0));
        assert!(!key.verify("ssh-ed25519", msg, &sig.0));
    }
}
