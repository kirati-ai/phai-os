//! The keys on the disk: a person's own key pair (~/.ssh/id_ed25519 and its .pub, as OpenSSH's
//! ssh-keygen writes them, so OpenSSH's tools and Phai's phai-ssh read the same files) and the
//! keys that may log in as them (~/.ssh/authorized_keys, sshd(8)'s AUTHORIZED_KEYS FILE FORMAT).
//!
//! What if...
//! - the pair is there already: never written over (a key someone else holds would stop working);
//! - authorized_keys holds lines Phai does not know (options, other kinds, comments): kept as
//!   they are, listed as what they are; only the line asked for is taken away;
//! - a pasted key is wrong (cut short, two keys, a private key, another kind): refused with why;
//! - the same key twice: refused, it is there already;
//! - the program stops while writing: through a file beside it, renamed (never half a file);
//! - modes: ~/.ssh 0700, the private key and authorized_keys 0600, as sshd's StrictModes wants.

use phai_ssh::keys::{base64_decode, base64_encode, fingerprint_of, HostKey, UserKey};
use std::io;
use std::path::{Path, PathBuf};

/// The kinds phai-ssh lets in (phai_ssh::keys::authorized_keys).
pub const KINDS: [&str; 2] = ["ssh-ed25519", "ssh-rsa"];

/// One key of an authorized_keys file, as it is listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Its line in the file (counted from 0), to take it away by.
    pub line: usize,
    /// ssh-ed25519, ssh-rsa, or what the line says.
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
            let readable = blob.as_ref().is_some_and(|b| UserKey::from_blob(b).is_some());
            Key { line: i, works: at == 0 && KINDS.contains(&kind.as_str()) && readable, fingerprint: blob.map(|b| fingerprint_of(&b)).unwrap_or_default(), kind, name }
        })
        .collect()
}

/// A pasted public key checked: its kind, blob and name, or why it cannot be let in.
pub fn check(pasted: &str) -> Result<(String, Vec<u8>, String), &'static str> {
    let text = pasted.trim();
    if text.contains("PRIVATE KEY") {
        return Err("นี่เป็นกุญแจส่วนตัว ห้ามส่งให้ใคร ให้วางกุญแจสาธารณะ (ไฟล์ .pub) แทน");
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() != 1 {
        return Err(if lines.is_empty() { "ยังไม่ได้วางกุญแจ" } else { "วางกุญแจทีละอัน (หนึ่งบรรทัด)" });
    }
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    let kind = words[0];
    if !KINDS.contains(&kind) {
        return Err("รับกุญแจชนิด ssh-ed25519 และ ssh-rsa กุญแจควรขึ้นต้นด้วยคำใดคำหนึ่งนี้");
    }
    let blob = words.get(1).and_then(|b| base64_decode(b)).ok_or("กุญแจไม่ครบ อาจคัดลอกมาไม่หมด ลองคัดลอกใหม่ทั้งบรรทัด")?;
    // the kind in the line must be the kind inside the key, and the key must be one
    let inner = blob.get(4..4 + u32::from_be_bytes(blob.get(..4).ok_or("กุญแจไม่ครบ")?.try_into().unwrap_or([0; 4])) as usize);
    if inner != Some(kind.as_bytes()) || UserKey::from_blob(&blob).is_none() {
        return Err("กุญแจนี้อ่านไม่ได้ อาจคัดลอกมาไม่หมด ลองคัดลอกใหม่ทั้งบรรทัด");
    }
    Ok((kind.to_string(), blob, words[2..].join(" ")))
}

/// `text` with the pasted key added at its end, named `name` when the key has no name; or why not.
pub fn add(text: &str, pasted: &str, name: &str) -> Result<String, &'static str> {
    let (kind, blob, own) = check(pasted)?;
    let fp = fingerprint_of(&blob);
    if list(text).iter().any(|k| k.works && k.fingerprint == fp) {
        return Err("มีกุญแจนี้อยู่แล้ว");
    }
    // a name keeps to the line: no new lines, nothing an option could be read from
    let name = if own.is_empty() { name } else { &own };
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("{kind} {}{}{}\n", base64_encode(&blob), if name.trim().is_empty() { "" } else { " " }, name.trim()));
    Ok(out)
}

/// `text` without line `line` (counted from 0); the others as they were.
pub fn remove(text: &str, line: usize) -> String {
    let mut out: String = text.lines().enumerate().filter(|(i, _)| *i != line).map(|(_, l)| format!("{l}\n")).collect();
    if out.trim().is_empty() {
        out.clear();
    }
    out
}

/// The person's own pair: their private key's file and its .pub.
pub fn own_files(home: &Path) -> (PathBuf, PathBuf) {
    (home.join(".ssh/id_ed25519"), home.join(".ssh/id_ed25519.pub"))
}

/// The person's own public key: its line (to give to others) and fingerprint, if they have one.
pub fn own_key(home: &Path) -> Option<(String, String)> {
    let line = std::fs::read_to_string(own_files(home).1).ok()?;
    let line = line.trim().to_string();
    let blob = line.split_whitespace().nth(1).and_then(base64_decode)?;
    Some((line.clone(), fingerprint_of(&blob)))
}

/// A new pair for the person, named `comment` (login@host): the private key 0600, the public 0644,
/// ~/.ssh 0700. Never over one that is there (AlreadyExists).
pub fn make(home: &Path, comment: &str, seed: [u8; 32], check: u32) -> io::Result<(String, String)> {
    let (private, public) = own_files(home);
    if private.exists() || public.exists() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    ssh_dir(home)?;
    let key = HostKey::from_seed(seed);
    let line = format!("ssh-ed25519 {} {comment}", base64_encode(&key.blob()));
    write_new(&private, key.to_openssh(comment, check).as_bytes(), 0o600)?;
    write_new(&public, format!("{line}\n").as_bytes(), 0o644)?;
    Ok((line, key.fingerprint()))
}

/// The keys that may log in as the person whose home is `home` (empty when there is no file).
pub fn read_allowed(home: &Path) -> String {
    std::fs::read_to_string(home.join(".ssh/authorized_keys")).unwrap_or_default()
}

/// authorized_keys written whole, 0600, through a file beside it.
pub fn write_allowed(home: &Path, text: &str) -> io::Result<()> {
    let dir = ssh_dir(home)?;
    let part = dir.join(".authorized_keys.part");
    let _ = std::fs::remove_file(&part);
    write_new(&part, text.as_bytes(), 0o600)?;
    std::fs::rename(&part, dir.join("authorized_keys"))
}

/// ~/.ssh, made 0700 when it is not there; a link there is refused (it could lead anywhere).
fn ssh_dir(home: &Path) -> io::Result<PathBuf> {
    let dir = home.join(".ssh");
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_symlink() || !m.is_dir() => return Err(io::Error::other("~/.ssh is not a folder")),
        Ok(_) => {}
        Err(_) => std::fs::create_dir(&dir)?,
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// A new file of `mode` (never over one: create_new, so not through a link either).
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-keys-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_pair_made_once_and_read_back() {
        let h = home("pair");
        assert!(own_key(&h).is_none());
        let (line, fp) = make(&h, "tester@phai", [7u8; 32], 0x1234_5678).unwrap();
        assert!(line.starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5") && line.ends_with(" tester@phai"), "{line}");
        assert_eq!(own_key(&h), Some((line.clone(), fp.clone())));
        // OpenSSH's private key file, read back by phai-ssh as the same key
        let private = std::fs::read_to_string(own_files(&h).0).unwrap();
        assert_eq!(HostKey::from_openssh(&private).unwrap().fingerprint(), fp);
        // never written over
        assert_eq!(make(&h, "x", [9u8; 32], 1).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(own_key(&h).unwrap().1, fp);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&h.join(".ssh")), 0o700);
            assert_eq!(mode(&own_files(&h).0), 0o600);
        }
        std::fs::remove_dir_all(&h).unwrap();
    }

    #[test]
    fn keys_added_listed_and_taken_away() {
        let a = format!("ssh-ed25519 {} somchai@laptop", base64_encode(&HostKey::from_seed([1u8; 32]).blob()));
        let b = format!("ssh-ed25519 {}", base64_encode(&HostKey::from_seed([2u8; 32]).blob()));
        let text = format!("# kept\nno-pty {a}\necdsa-sha2-nistp256 AAAA odd\n");
        let t = add(&text, &format!("  {a}\n"), "").unwrap();
        let keys = list(&t);
        assert_eq!(keys.len(), 3, "{keys:?}");
        assert!(!keys[0].works, "options before it: phai-ssh does not let it in");
        assert!(!keys[1].works && keys[1].kind == "ecdsa-sha2-nistp256");
        assert!(keys[2].works && keys[2].name == "somchai@laptop" && keys[2].fingerprint.starts_with("SHA256:"));
        assert_eq!(add(&t, &a, "").unwrap_err(), "มีกุญแจนี้อยู่แล้ว");
        // a key with no name takes the one given; a new line in a name stays out
        let t = add(&t, &b, "โน้ตบุ๊ก\nfrom=\"x\"").unwrap();
        assert_eq!(list(&t).last().unwrap().name, "โน้ตบุ๊กfrom=\"x\"");
        assert_eq!(t.lines().count(), 5);
        // taken away: only that line
        let t = remove(&t, 3);
        assert!(t.starts_with("# kept\nno-pty ") && !t.contains("somchai@laptop\nssh"), "{t}");
        assert_eq!(list(&t).iter().filter(|k| k.works).count(), 1);
        assert_eq!(remove("x\n", 0), "");
    }

    #[test]
    fn what_cannot_be_let_in_says_why() {
        let good = base64_encode(&HostKey::from_seed([3u8; 32]).blob());
        assert!(check("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n").unwrap_err().contains("กุญแจส่วนตัว"));
        assert_eq!(check("").unwrap_err(), "ยังไม่ได้วางกุญแจ");
        assert!(check(&format!("ssh-ed25519 {good}\nssh-ed25519 {good}")).unwrap_err().contains("ทีละอัน"));
        assert!(check(&format!("ecdsa-sha2-nistp256 {good}")).unwrap_err().contains("ssh-ed25519"));
        assert!(check(&format!("ssh-ed25519 {}", &good[..20])).is_err(), "cut short");
        assert!(check(&format!("ssh-rsa {good}")).unwrap_err().contains("อ่านไม่ได้"), "the kind inside is another");
        assert!(check("ssh-ed25519 !!!").is_err());
        assert_eq!(check(&format!("ssh-ed25519 {good} a b")).unwrap().2, "a b");
        // a written file read back whole
        let h = home("allowed");
        write_allowed(&h, &format!("ssh-ed25519 {good} x\n")).unwrap();
        assert_eq!(list(&read_allowed(&h)).len(), 1);
        write_allowed(&h, "").unwrap();
        assert_eq!(read_allowed(&h), "");
        std::fs::remove_dir_all(&h).unwrap();
    }
}
