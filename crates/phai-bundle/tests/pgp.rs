//! The signature reader against messages made by GnuPG 2 (tests/pgp, 2026-12-30: throw-away keys a (RSA 2048), b (Ed25519), c (RSA 2048)).

use phai_bundle::pgp::{keys, text, Key};

const TEXT: &str = "Origin: Trial\nSuite: stable\n-dash first\n- dash and space\n\nตัวไทย\nend\n";
const RSA256: &str = include_str!("pgp/rsa256.txt");

fn unix(s: &str) -> String {
    s.replace("\r\n", "\n")
}

fn of(all: &[&str]) -> Vec<Key> {
    all.iter().flat_map(|a| keys(&unix(a))).collect()
}

#[test]
fn what_gnupg_signed_is_believed_by_the_right_key_alone() {
    let (a, b, c) = (of(&[include_str!("pgp/a.asc")]), of(&[include_str!("pgp/b.asc")]), of(&[include_str!("pgp/c.asc")]));
    assert!(matches!((&a[..], &b[..], &c[..]), ([Key::Rsa(_)], [Key::Ed25519(_)], [Key::Rsa(_)])));
    for (said, by) in [(RSA256, &a), (include_str!("pgp/rsa512.txt"), &a), (include_str!("pgp/ed.txt"), &b), (include_str!("pgp/two.txt"), &a), (include_str!("pgp/two.txt"), &c)] {
        assert_eq!(text(&unix(said), by).as_deref(), Some(TEXT));
        // the lines' ends as a machine with Windows has them
        assert_eq!(text(&unix(said).replace('\n', "\r\n"), by).as_deref(), Some(TEXT));
    }
    assert_eq!(text(&unix(RSA256), &c), None);
    assert_eq!(text(&unix(RSA256), &b), None);
    assert_eq!(text(&unix(RSA256), &[]), None);
    assert_eq!(text(&unix(include_str!("pgp/ed.txt")), &a), None);
}

#[test]
fn weak_hashes_and_unknown_demands_are_refused() {
    let a = of(&[include_str!("pgp/a.asc")]);
    assert_eq!(text(&unix(include_str!("pgp/sha1.txt")), &a), None);
    assert_eq!(text(&unix(include_str!("pgp/critical.txt")), &a), None);
}

#[test]
fn one_changed_letter_anywhere_is_seen_and_nothing_panics() {
    let a = of(&[include_str!("pgp/a.asc")]);
    let m = unix(RSA256);
    let begins = m.find("Origin").unwrap();
    let signature = m.find("\n-----BEGIN PGP SIGNATURE").unwrap();
    for i in 0..m.len() {
        let mut b = m.clone().into_bytes();
        b[i] ^= 1;
        let Ok(s) = String::from_utf8(b) else { continue };
        let got = text(&s, &a);
        if (begins..signature).contains(&i) {
            assert_eq!(got, None, "byte {i}");
        } else if let Some(t) = got {
            // in the armour's own words or its checksum: the text is the one that was signed
            assert_eq!(t, TEXT, "byte {i}");
        }
    }
    for n in 0..m.len() {
        if let Some(s) = m.get(..n) {
            assert!(text(s, &a).is_none_or(|t| t == TEXT));
        }
    }
    assert_eq!(text(&format!("read me\n{m}"), &a), None);
    assert_eq!(text(&format!("{m}read me\n"), &a), None);
    assert_eq!(text(&m.replacen("Hash: SHA256\n", "Hash: SHA256\nOrigin: me\n", 1), &a), None);
    let lines = m.replacen("\nend\n", "\nend\nmore\n", 1);
    assert_eq!(text(&lines, &a), None);
}

/// Debian's own list, when it is on this computer (tools/deb-get.py's folder); GnuPG says "Good signature" of it by both keys.
#[test]
fn debians_own_list() {
    let Ok(m) = std::fs::read_to_string("D:/fork-try/debian/index/InRelease") else { return };
    for k in [include_str!("../keys/archive-key-13.asc"), include_str!("../keys/release-13.asc")] {
        let t = text(&m, &of(&[k])).expect("signed");
        assert!(t.contains("\nCodename: trixie\n") && t.contains(" main/binary-amd64/Packages.xz\n"));
    }
    assert_eq!(text(&m, &of(&[include_str!("pgp/a.asc")])), None);
    assert_eq!(text(&m.replacen("Version: 13", "Version: 14", 1), &of(&[include_str!("../keys/archive-key-13.asc")])), None);
}

/// openSUSE's own list of lists (Leap 16.0, 2026-12-29) and the signature beside it, of version 3; GnuPG believes it too.
#[test]
fn a_signature_in_a_file_of_its_own() {
    let k = of(&[include_str!("../keys/opensuse.asc")]);
    let (list, sig) = (unix(include_str!("pgp/repomd.xml")), unix(include_str!("pgp/repomd.xml.asc")));
    assert!(phai_bundle::pgp::apart(list.as_bytes(), &sig, &k));
    assert!(!phai_bundle::pgp::apart(list.as_bytes(), &sig, &of(&[include_str!("pgp/a.asc")])));
    for i in (0..list.len()).step_by(997) {
        let mut b = list.clone().into_bytes();
        b[i] ^= 1;
        assert!(!phai_bundle::pgp::apart(&b, &sig, &k), "{i}");
    }
    for i in 0..sig.len() {
        let mut s = sig.clone().into_bytes();
        s[i] ^= 1;
        let _ = String::from_utf8(s).map(|s| phai_bundle::pgp::apart(list.as_bytes(), &s, &k));
        phai_bundle::pgp::apart(list.as_bytes(), &sig[..i], &k);
    }
}
