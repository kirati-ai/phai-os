use super::*;

const SEED: [u8; 32] = [9; 32];

fn files() -> Vec<(String, u32, Vec<u8>)> {
    vec![
        ("usr/local/bin/phai".into(), 0o755, b"#!new phai\n".repeat(500)),
        ("usr/local/bin/phaid".into(), 0o755, (0..20_000u32).map(|i| (i * 31 % 251) as u8).collect()),
        ("etc/phai-release".into(), 0o644, b"NAME=\"Phai Server\"\nVERSION_ID=0.1.1\nPRETTY_NAME=\"Phai Server 0.1.1\"\n".to_vec()),
    ]
}

fn update() -> Vec<u8> {
    make(&SEED, "server", "0.1.1", Some("0.1.0"), "2026-12-02T09:00:00Z", &files()).unwrap()
}

fn trusted() -> Vec<[u8; 32]> {
    vec![ed25519::public_key(&SEED)]
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phai-update-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_made_update_checks() {
    let u = read(&update(), &trusted()).unwrap();
    assert_eq!(u.manifest.version, "0.1.1");
    assert_eq!(u.files.len(), 3);
    assert_eq!(u.files[0].1, files()[0].2);
    assert_eq!(update(), update(), "the same input makes the same file");
    assert!(update().starts_with(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3]));
}

#[test]
fn one_bit_changed_anywhere_is_refused() {
    let good = update();
    let mut checked = 0;
    // every bit of the first and last 200 bytes, then a bit of every 7th byte
    let positions: Vec<usize> = (0..good.len()).filter(|&i| i < 200 || i + 200 >= good.len() || i % 7 == 0).collect();
    for &i in &positions {
        for bit in 0..8 {
            if i >= 200 && i + 200 < good.len() && bit != i % 8 {
                continue;
            }
            let mut bad = good.clone();
            bad[i] ^= 1 << bit;
            assert!(read(&bad, &trusted()).is_err(), "byte {i} bit {bit} changed and still accepted");
            checked += 1;
        }
    }
    assert!(checked > 3000, "{checked}");
}

#[test]
fn another_key_is_refused() {
    let other = make(&[5; 32], "server", "0.1.1", None, "", &files()).unwrap();
    assert!(matches!(read(&other, &trusted()), Err(Error::Signature(m)) if m.contains("not trusted")));
    // the right key named in the trailer but the signature made by another: refused too
    let mut forged = other.clone();
    let n = forged.len();
    forged[n - 96..n - 64].copy_from_slice(&ed25519::public_key(&SEED));
    assert!(matches!(read(&forged, &trusted()), Err(Error::Signature(m)) if m.contains("does not match")));
}

#[test]
fn contents_must_match_the_manifest() {
    // a file in the archive the manifest does not list, made and signed as a real update would be
    let mut fs = files();
    let manifest = Manifest { product: "server".into(), version: "0.1.1".into(), from: None, made: String::new(), news: News::default(), files: fs.iter().map(|(p, m, d)| Entry { mode: *m, size: d.len() as u64, sha256: Sha256::digest(d), path: p.clone() }).collect() };
    fs.push(("etc/extra".into(), 0o644, b"x".to_vec()));
    let mut tar = phai_tar::Writer::new(Vec::new());
    let add = |w: &mut phai_tar::Writer<Vec<u8>>, p: &str, d: &[u8]| {
        let mut h = phai_tar::Header::new(p.as_bytes().to_vec(), phai_tar::Kind::File);
        h.size = d.len() as u64;
        w.member(&h, d).unwrap();
    };
    add(&mut tar, "phai-update/manifest", manifest.to_text().as_bytes());
    for (p, _, d) in &fs {
        add(&mut tar, &format!("files/{p}"), d);
    }
    let mut out = phai_gzip::gzip(&tar.finish().unwrap());
    let sig = ed25519::sign(&SEED, &out);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&ed25519::public_key(&SEED));
    out.extend_from_slice(&sig);
    assert!(matches!(read(&out, &trusted()), Err(Error::Contents(m)) if m.contains("etc/extra")));
}

#[test]
fn manifests_and_versions() {
    assert_eq!(compare_versions("0.1.10", "0.1.9"), Ordering::Greater);
    assert_eq!(compare_versions("1.0", "1.0.0"), Ordering::Equal);
    let u = read(&update(), &trusted()).unwrap();
    assert!(check_versions(&u, "server", "0.1.0").is_ok());
    assert!(matches!(check_versions(&u, "server", "0.1.1"), Err(Error::Version(_))), "not newer");
    assert!(matches!(check_versions(&u, "desktop", "0.1.0"), Err(Error::Version(_))), "another product");
    assert!(matches!(check_versions(&u, "server", "0.0.9"), Err(Error::Version(_))), "older than from");
    for bad in ["format = 2\nproduct = server\nversion = 1\nfile = 644 1 00 a", "format = 1\nproduct = server\nversion = 1.x\n", "format = 1\nproduct = server\nversion = 1\nfile = 644 1 0000000000000000000000000000000000000000000000000000000000000000 ../etc/passwd\n"] {
        assert!(Manifest::parse(bad).is_err(), "{bad}");
    }
    assert!(make(&SEED, "server", "0.1.1", None, "", &[("/etc/x".into(), 0o644, vec![])]).is_err(), "an absolute path");
}

#[test]
fn apply_and_resume_after_a_stop() {
    let root = temp("root");
    let state = temp("state");
    std::fs::create_dir_all(root.join("usr/local/bin")).unwrap();
    std::fs::write(root.join("usr/local/bin/phai"), b"old").unwrap();
    let u = read(&update(), &trusted()).unwrap();
    // stopped after one rename, as a power cut would
    apply(&u, &root, &state, Some(1)).unwrap();
    assert_eq!(std::fs::read_to_string(state.join("state")).unwrap(), "applying 0.1.1\n");
    let done_count = files().iter().filter(|(p, _, d)| std::fs::read(root.join(p)).ok().as_deref() == Some(&d[..])).count();
    assert_eq!(done_count, 1, "one file new, the rest old or not yet there");
    // what resume does when phaid starts
    assert_eq!(resume(&root, &state).unwrap(), Some("0.1.1".into()));
    for (p, _, d) in files() {
        assert_eq!(std::fs::read(root.join(&p)).unwrap(), d, "{p}");
    }
    assert_eq!(std::fs::read_to_string(state.join("state")).unwrap(), "done 0.1.1\n");
    assert!(!state.join("staged").exists());
    assert_eq!(resume(&root, &state).unwrap(), None, "nothing more to do");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&state);
}

/// An update never leaves a phai-init with a firewall file it refuses (a boot without a firewall).
#[test]
fn a_service_file_an_older_phai_init_refuses_is_not_carried() {
    let make = |fs: &[(&str, &str)]| {
        let fs: Vec<_> = fs.iter().map(|(p, d)| (p.to_string(), 0o644, d.as_bytes().to_vec())).collect();
        make(&SEED, "server", "0.1.1", None, "", &fs).map(|u| read(&u, &trusted()).unwrap())
    };
    let (fw, init) = ("etc/phai/services/phai-fw", ("usr/local/bin/phai-init", "elf"));
    // the CD's own, alone
    assert!(make(&[(fw, include_str!("../../../server/iso/overlay/etc/phai/services/phai-fw"))]).is_ok());
    assert!(make(&[("etc/phai/firewall.conf", "tcp 22 SSH\n")]).is_err(), "the machine's own ports");
    // a newer bare key: never in the firewall's; in another's only with phai-init beside it
    let new = "run = a\nonce = yes\nstays = b\n";
    assert!(matches!(make(&[(fw, new)]), Err(Error::Contents(m)) if m.contains("stays")));
    assert!(make(&[(fw, new), init]).is_err(), "a power cut between the two renames");
    assert!(make(&[("etc/phai/services/x", new)]).is_err());
    assert!(make(&[("etc/phai/services/x", new), init]).is_ok());
}

/// A new phai-fw renews the rules once, whoever put it there; one that could not is asked again.
#[test]
fn a_new_phai_fw_renews_the_rules_once() {
    use std::cell::Cell;
    let (d, state) = (temp("fw"), temp("fw-state"));
    std::fs::create_dir_all(&d).unwrap();
    let (program, asked) = (d.join("phai-fw"), Cell::new(0));
    let ask = |said: Result<&str, &str>| {
        let said = said.map(str::to_string).map_err(str::to_string);
        firewall::follow(&program, &state, &|p| {
            assert_eq!(p, program);
            asked.set(asked.get() + 1);
            said.clone()
        })
    };
    assert_eq!(ask(Ok("x")), None, "a Desktop has none");
    std::fs::write(&program, "one").unwrap();
    assert_eq!(ask(Ok("put in again")), Some(Ok("put in again".into())), "never asked before");
    assert_eq!(ask(Ok("x")), None);
    std::fs::write(&program, "two").unwrap();
    assert_eq!(ask(Err("cut; the rules from before stay")), Some(Err("cut; the rules from before stay".into())));
    assert_eq!(ask(Ok("put in again")), Some(Ok("put in again".into())), "not done, so asked again");
    assert_eq!(ask(Ok("x")), None);
    assert_eq!(asked.get(), 3);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&state);
}
