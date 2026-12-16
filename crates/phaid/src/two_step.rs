//! The admins' second step at sign-in (docs/decisions.md 2026-12-16): each admin's TOTP secret (RFC 6238) and the step
//! used last (a code counts once), kept in /etc/phai/two-step, root's alone (0600), written whole through a file beside
//! it. A line is `login<TAB>BASE32 secret<TAB>last step`. The backups carry it, sealed (phai-backup seal.rs).
//!
//! What if: the file is missing (nobody has one: each sets it up at the next sign-in), too long or with broken lines
//! (at most 64 KiB and 1,024 lines read; a broken line is skipped, and kept out when the file is written again); a
//! name with a tab or a line break (refused: it would split a line); two sign-ins at once (one at a time).

#![cfg_attr(not(unix), allow(dead_code))]

use std::path::Path;
use std::sync::Mutex;

pub const FILE: &str = "/etc/phai/two-step";
const MOST_BYTES: usize = 64 << 10;
const MOST_LINES: usize = 1024;

static ONE: Mutex<()> = Mutex::new(());

/// Each good line of `text`: (login, secret, last step used).
fn lines(text: &str) -> Vec<(String, Vec<u8>, Option<u64>)> {
    let text = if text.len() > MOST_BYTES { &text[..text.floor_char_boundary(MOST_BYTES)] } else { text };
    text.lines()
        .take(MOST_LINES)
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (login, secret, last) = (f.next()?, f.next()?, f.next());
            let secret = phai_crypto::otp::from_base32(secret).filter(|s| s.len() >= 10 && s.len() <= 64)?;
            (!login.is_empty() && login.len() <= 32).then(|| (login.to_string(), secret, last.and_then(|x| x.trim().parse().ok())))
        })
        .collect()
}

/// `login`'s secret and the step used last, in `text`.
pub fn read(text: &str, login: &str) -> Option<(Vec<u8>, Option<u64>)> {
    lines(text).into_iter().find(|l| l.0 == login).map(|l| (l.1, l.2))
}

/// `text` with `login`'s line made `kept` (None: taken away); the other good lines as they were.
pub fn write(text: &str, login: &str, kept: Option<(&[u8], u64)>) -> Result<String, String> {
    if login.is_empty() || login.len() > 32 || login.contains(['\t', '\n', '\r']) {
        return Err(format!("not a name for the second step: {login:?}"));
    }
    let mut out = String::new();
    for (l, s, last) in lines(text).into_iter().filter(|l| l.0 != login) {
        out += &format!("{l}\t{}\t{}\n", phai_crypto::otp::base32(&s), last.map(|x| x.to_string()).unwrap_or_default());
    }
    if let Some((secret, used)) = kept {
        out += &format!("{login}\t{}\t{used}\n", phai_crypto::otp::base32(secret));
    }
    Ok(out)
}

/// `login`'s second step on this machine.
pub fn get(login: &str) -> Option<(Vec<u8>, Option<u64>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    read(&std::fs::read_to_string(FILE).unwrap_or_default(), login)
}

/// Keeps `login`'s second step on this machine (None: cleared).
pub fn keep(login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
    keep_at(Path::new(FILE), login, kept)
}

/// [`keep`] in the file `at`.
pub fn keep_at(at: &Path, login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let new = write(&std::fs::read_to_string(at).unwrap_or_default(), login, kept)?;
    crate::link::write_atomic(at, &new, true).map_err(|e| format!("{}: {e}", at.display()))
}

/// A person gone from the directory (`etc`: the folder of passwd and phai/two-step): their second step goes too, so
/// a new person given the same name later never takes the old phone's codes. No file, nothing to do.
pub fn forget(etc: &Path, login: &str) -> Result<(), String> {
    let at = etc.join("phai").join("two-step");
    if !at.exists() {
        return Ok(());
    }
    keep_at(&at, login, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_line_by_line() {
        let k = b"12345678901234567890";
        let t = write("", "rung", Some((k, 59_866_666))).unwrap();
        assert_eq!(t, format!("rung\t{}\t59866666\n", phai_crypto::otp::base32(k)));
        assert_eq!(read(&t, "rung"), Some((k.to_vec(), Some(59_866_666))));
        assert_eq!(read(&t, "noi"), None);
        // another admin added, the first kept; a broken line dropped; one taken away
        let t2 = write(&format!("{t}broken line\nx\tNOT*B32\t1\n"), "noi", Some((&[9u8; 20], 5))).unwrap();
        assert_eq!(t2.lines().count(), 2, "{t2}");
        assert_eq!(read(&t2, "rung").unwrap().0, k.to_vec());
        let t3 = write(&t2, "rung", None).unwrap();
        assert!(read(&t3, "rung").is_none() && read(&t3, "noi").is_some());
        // a name that would split a line
        for bad in ["", "a\tb", "a\nb", &"x".repeat(33)] {
            assert!(write("", bad, Some((k, 1))).is_err(), "{bad:?}");
        }
        // a huge file: only its first 64 KiB, at most 1,024 lines
        let many: String = (0..5000).map(|i| format!("u{i}\t{}\t1\n", phai_crypto::otp::base32(k))).collect();
        assert_eq!(lines(&many).len(), MOST_LINES);
        assert!(read(&many, "u4999").is_none());
    }

    /// Removing a person takes their line away, the file root's alone (0600 on Linux); no file, none made.
    #[test]
    fn a_person_gone_takes_their_code_along() {
        let etc = std::env::temp_dir().join(format!("phaid-two-step-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&etc);
        std::fs::create_dir_all(etc.join("phai")).unwrap();
        forget(&etc, "rung").unwrap();
        assert!(!etc.join("phai/two-step").exists(), "no file made");
        let at = etc.join("phai/two-step");
        keep_at(&at, "rung", Some((b"12345678901234567890", 7))).unwrap();
        keep_at(&at, "noi", Some((&[3u8; 20], 8))).unwrap();
        forget(&etc, "rung").unwrap();
        let t = std::fs::read_to_string(&at).unwrap();
        assert!(read(&t, "rung").is_none() && read(&t, "noi").is_some(), "{t}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&etc);
    }
}
