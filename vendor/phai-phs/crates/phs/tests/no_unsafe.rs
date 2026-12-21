//! Lesson 2 of docs/status.md (memory that isn't safe leads to running someone's code): every
//! crate a visitor's bytes reach keeps `#![forbid(unsafe_code)]`, and this test fails the day one
//! loses it. phai-http, phai-tar and phai-crypto are phai-os's (the family's one copy, read by path
//! from ../phai-os, or from vendor/phai-os in a source package made by tools/package.sh). phai-crypto
//! denies `unsafe` (phai-os 2026-12-18, cbf76e2): one file, aes_ni.rs, may hold it, to call the
//! processor's AES-NI and PCLMULQDQ for AES-GCM; this test fails the day the deny goes or `unsafe` is
//! allowed in any other file (phai-os's own test checks the same). phai-gzip is Phai Studio's (read by
//! path from ../phai-studio, or vendor/phai-studio in a source package) and forbids it. phai-beneath, phai-box, phai-sys, phai-fw,
//! phai-alloc, phai-ssh, phai-tls and phs-keep call the system (random bytes, the machine's roots, the
//! listening socket) and are not
//! on the list.

use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "crates/phs/src/lib.rs",
    "crates/phs-compile/src/lib.rs",
    "crates/phs-convert/src/lib.rs",
    "crates/phs-db/src/lib.rs",
    "crates/phs-form/src/lib.rs",
    "apps/phs/src/main.rs",
];

/// phai-os's crates PHS's visitors reach, which forbid `unsafe`.
const FROM_PHAI_OS: &[&str] = &["phai-http", "phai-tar"];

/// Phai Studio's crates PHS's visitors reach (compressed bodies), which forbid `unsafe`.
const FROM_STUDIO: &[&str] = &["phai-gzip"];

/// Where Phai Studio's crates are: beside phai-phs, or in a source package's vendor/.
fn studio(root: &Path) -> PathBuf {
    let beside = root.join("../phai-studio/crates");
    if beside.is_dir() {
        beside
    } else {
        root.join("vendor/phai-studio/crates")
    }
}

/// phai-crypto denies `unsafe` and allows it in this one file alone.
const CRYPTO_UNSAFE_FILE: &str = "aes_ni.rs";

/// Where phai-os's crates are: beside phai-phs, or in a source package's vendor/.
fn phai_os(root: &Path) -> PathBuf {
    let beside = root.join("../phai-os/crates");
    if beside.is_dir() {
        beside
    } else {
        root.join("vendor/phai-os/crates")
    }
}

#[test]
fn every_crate_at_the_door_forbids_unsafe_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let attr = concat!("#![forbid(", "unsafe_code)]");
    let has = |f: &Path| {
        let src = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(src.lines().any(|l| l.trim() == attr), "{} has lost {attr}", f.display());
    };
    for f in FORBIDDEN {
        has(&root.join(f));
    }
    let os = phai_os(&root);
    for c in FROM_PHAI_OS {
        has(&os.join(c).join("src/lib.rs"));
    }
    let st = studio(&root);
    for c in FROM_STUDIO {
        has(&st.join(c).join("src/lib.rs"));
    }
    let crypto = os.join("phai-crypto/src");
    let lib = std::fs::read_to_string(crypto.join("lib.rs")).expect("phai-crypto's lib.rs");
    let deny = concat!("#![deny(", "unsafe_code)]");
    assert!(lib.lines().any(|l| l.trim() == deny || l.trim() == attr), "phai-crypto has lost {deny}");
    let mut stack = vec![crypto.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().map_or(true, |x| x != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            assert!(!text.contains(concat!("#![allow(", "unsafe_code)]")), "{} allows unsafe for a whole module", p.display());
            if p.file_name().map_or(true, |n| n != CRYPTO_UNSAFE_FILE) {
                assert!(!text.contains(concat!("allow(", "unsafe_code)")), "{} allows unsafe outside {CRYPTO_UNSAFE_FILE}", p.display());
            }
        }
    }
}
