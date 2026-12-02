//! Real chains (testdata/, kept 2026-12-02 from th.wikipedia.org, www.microsoft.com and github.com
//! with the roots they ended at in Alpine's bundle), checked at a fixed time: accepted as they are,
//! refused with the wrong name, too late, too early, without their root, or with a changed byte.

use crate::cert::{check_chain, Cert, Key, Problem};

macro_rules! chain {
    ($h:literal, $($i:literal),*) => {
        (vec![$(include_bytes!(concat!("../testdata/", $h, "-", $i, ".der")).to_vec()),*], Cert::parse(include_bytes!(concat!("../testdata/", $h, "-root.der"))).unwrap())
    };
}

/// 2026-12-02 23:00 in Thailand.
const NOW: i64 = 1_796_227_200;

#[test]
fn real_chains_are_accepted() {
    let (c, r) = chain!("th.wikipedia.org", "0", "1", "2", "3");
    let (leaf, i) = check_chain(&c, "th.wikipedia.org", &[r.clone()], NOW).unwrap();
    assert_eq!(i, 0);
    assert!(leaf.names("th.wikipedia.org") && leaf.names("en.wikipedia.org"), "{:?}", leaf.dns_names);
    let (c2, r2) = chain!("www.microsoft.com", "0", "1", "2");
    let (l2, _) = check_chain(&c2, "www.microsoft.com", &[r.clone(), r2.clone()], NOW).unwrap();
    assert!(matches!(l2.key, Key::Rsa(_) | Key::P256(_) | Key::P384(_)));
    let (c3, r3) = chain!("github.com", "0", "1", "2");
    assert!(check_chain(&c3, "github.com", &[r2.clone(), r3.clone()], NOW).is_ok());
}

#[test]
fn wrong_name_dates_and_roots_are_refused() {
    let (c, r) = chain!("github.com", "0", "1", "2");
    assert_eq!(check_chain(&c, "example.com", &[r.clone()], NOW).unwrap_err(), Problem::WrongName);
    assert_eq!(check_chain(&c, "evil.github.com.example", &[r.clone()], NOW).unwrap_err(), Problem::WrongName);
    let leaf = Cert::parse(&c[0]).unwrap();
    assert_eq!(check_chain(&c, "github.com", &[r.clone()], leaf.not_after + 1).unwrap_err(), Problem::Expired);
    assert_eq!(check_chain(&c, "github.com", &[r.clone()], leaf.not_before - 1).unwrap_err(), Problem::NotYetValid);
    // another root: no chain to trust
    let (_, other) = chain!("www.microsoft.com", "0");
    assert_eq!(check_chain(&c, "github.com", &[other], NOW).unwrap_err(), Problem::Untrusted);
    // a byte of the signed part changed: the signature no longer holds
    let mut bad = c.clone();
    let n = bad[0].len();
    bad[0][n / 2] ^= 1;
    let r = check_chain(&bad, "github.com", &[r], NOW);
    assert!(matches!(r, Err(Problem::Untrusted) | Err(Problem::Unreadable(0)) | Err(Problem::WrongName)), "{r:?}");
}

#[test]
fn wildcards_cover_one_label() {
    let (c, _) = chain!("th.wikipedia.org", "0");
    let leaf = Cert::parse(&c[0]).unwrap();
    assert!(leaf.dns_names.iter().any(|n| n.starts_with("*.")));
    assert!(leaf.names("th.m.wikipedia.org"), "{:?}", leaf.dns_names);
    assert!(!leaf.names("a.b.c.wikipedia.org"));
    assert!(!leaf.names("wikipedia.org.evil.example"));
}
