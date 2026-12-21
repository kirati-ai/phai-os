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

use phai_ssh::keys::{base64_decode, base64_encode, fingerprint_of, HostKey};
use std::io;
use std::path::{Path, PathBuf};

// The keys of an authorized_keys file, checked, added and taken away: phai-ssh's `authorized`
// (lifted from here on 2026-12-21, so SSH access in แผงควบคุม uses the same code; ECDSA grew there).
pub use phai_ssh::authorized::{add, check, kind_words, list, remove, Key};

/// The kinds phai-ssh lets in (phai_ssh::keys::authorized_keys).
pub use phai_ssh::keys::KINDS;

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
    fn the_allowed_file_written_whole() {
        let good = base64_encode(&HostKey::from_seed([3u8; 32]).blob());
        // a written file read back whole
        let h = home("allowed");
        write_allowed(&h, &format!("ssh-ed25519 {good} x\n")).unwrap();
        assert_eq!(list(&read_allowed(&h)).len(), 1);
        write_allowed(&h, "").unwrap();
        assert_eq!(read_allowed(&h), "");
        std::fs::remove_dir_all(&h).unwrap();
    }
}
