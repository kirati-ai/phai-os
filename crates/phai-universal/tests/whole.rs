//! A family made here: its packages, its signed list, its site on this computer; and all a person does with it, from the list to the removal.

use phai_bundle::debian::Release;
use phai_bundle::pgp::hex;
use phai_crypto::{ed25519, sha512::Sha512, Sha256};
use phai_tar::{Header, Kind, Writer};
use phai_universal::family::{Family, Source, ARCH};
use phai_universal::programs::{self, installed, newer, plan, remove, start, What};
use phai_universal::{lists, Home, Trouble, Work};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

fn tar(items: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut w = Writer::new(vec![]);
    for (name, data, mode) in items {
        let mut h = Header::new(*name, Kind::File);
        (h.mode, h.size) = (*mode, data.len() as u64);
        w.member(&h, *data).unwrap();
    }
    w.finish().unwrap()
}

fn deb(name: &str, version: &str, needs: &str, arch: &str, files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let control = format!("Package: {name}\nVersion: {version}\nArchitecture: {arch}\nInstalled-Size: 4\nDepends: {needs}\nDescription: {name} for a trial\n");
    let mut out = b"!<arch>\n".to_vec();
    for (n, data) in [("debian-binary", b"2.0\n".to_vec()), ("control.tar", tar(&[("./control", control.as_bytes(), 0o644)])), ("data.tar", tar(files))] {
        out.extend(format!("{n:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 100644, data.len()).bytes());
        out.extend(data);
        if out.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    out
}

/// `.xz` with nothing pressed together (its format's 5.3.1: LZMA2 chunks as they are).
fn xz(data: &[u8]) -> Vec<u8> {
    let crc = |b: &[u8]| phai_gzip::crc32(b).to_le_bytes();
    let vli = |mut n: usize| { let mut v = vec![]; while n > 127 { v.push(n as u8 | 128); n >>= 7; } v.push(n as u8); v };
    let mut out = b"\xFD7zXZ\0\0\0".to_vec();
    out.extend(crc(&[0, 0]));
    let head = [2, 0, 0x21, 1, 0x16, 0, 0, 0];
    let mut block = head.to_vec();
    block.extend(crc(&head));
    for (i, c) in data.chunks(1 << 16).enumerate() {
        block.push(if i == 0 { 1 } else { 2 });
        block.extend((c.len() as u16).wrapping_sub(1).to_be_bytes());
        block.extend(c);
    }
    block.push(0);
    let mut index = vec![0, 1];
    index.extend(vli(block.len()));
    index.extend(vli(data.len()));
    index.resize(index.len().next_multiple_of(4), 0);
    index.extend(crc(&index));
    block.resize(block.len().next_multiple_of(4), 0);
    out.extend(block);
    let mut end = (index.len() as u32 / 4 - 1).to_le_bytes().to_vec();
    end.extend([0, 0]);
    out.extend(index);
    out.extend(crc(&end));
    out.extend(end);
    out.extend(b"YZ");
    out
}

const SEED: [u8; 32] = [7; 32];

fn armour(kind: &str, b: &[u8]) -> String {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut t = String::new();
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, x| n << 8 | u32::from(*x)) << (8 * (3 - c.len()));
        for i in 0..4 {
            t.push(if i > c.len() { '=' } else { SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char });
        }
    }
    let lines: Vec<&str> = t.as_bytes().chunks(64).map(|l| std::str::from_utf8(l).unwrap()).collect();
    format!("-----BEGIN PGP {kind}-----\n\n{}\n-----END PGP {kind}-----\n", lines.join("\n"))
}

/// A key and a clear signed text of RFC 9580's kind 27 (Ed25519).
fn key() -> &'static str {
    let mut b = vec![0xC0 | 6, 38, 4, 0, 0, 0, 0, 27];
    b.extend(ed25519::public_key(&SEED));
    Box::leak(armour("PUBLIC KEY BLOCK", &b).into_boxed_str())
}

fn signed(text: &str) -> String {
    let text = text.trim_end();
    let hashed = [4, 1, 27, 10, 0, 0];
    let mut all = text.replace('\n', "\r\n").into_bytes();
    all.extend(hashed);
    all.extend([4, 0xff, 0, 0, 0, 6]);
    let digest = Sha512::digest(&all);
    let mut b = vec![0xC0 | 2, 74];
    b.extend(hashed);
    b.extend([0, 0, digest[0], digest[1]]);
    b.extend(ed25519::sign(&SEED, &digest));
    b[1] = (b.len() - 2) as u8;
    format!("-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA512\n\n{text}\n{}", armour("SIGNATURE", &b))
}

fn serve(files: Files, asked: Arc<Mutex<Vec<String>>>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (files, asked) = (files.clone(), asked.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s);
                loop {
                    let (mut head, mut line) = (vec![], String::new());
                    while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                        head.push(std::mem::take(&mut line));
                    }
                    let Some(path) = head.first().and_then(|l| l.split(' ').nth(1)).map(str::to_owned) else { return };
                    asked.lock().unwrap().push(path.clone());
                    let body = files.lock().unwrap().get(&path).cloned();
                    let range = head.iter().find_map(|h| h.to_lowercase().strip_prefix("range: bytes=").and_then(|v| { let (a, b) = v.trim().split_once('-')?; Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)) }));
                    let (status, more, body) = match (body, range) {
                        (None, _) => ("404 Not Found", String::new(), vec![]),
                        (Some(b), Some((x, y))) => ("206 Partial Content", format!("Content-Range: bytes {x}-{y}/{}\r\n", b.len()), b[x..=y.min(b.len() - 1)].to_vec()),
                        (Some(b), None) => ("200 OK", String::new(), b),
                    };
                    let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n{more}\r\n", body.len());
                    if r.get_mut().write_all(head.as_bytes()).and_then(|()| r.get_mut().write_all(&body)).is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

struct Made {
    files: Files,
    asked: Arc<Mutex<Vec<String>>>,
    family: Family,
    home: Home,
    dir: PathBuf,
}

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];
const DESKTOP: &[u8] = b"[Desktop Entry]\nType=Application\nName=Shop\nName[th]=\xE0\xB8\xA3\xE0\xB9\x89\xE0\xB8\xB2\xE0\xB8\x99\nExec=shop %U\nIcon=shop\n";

impl Made {
    fn new(name: &str) -> Made {
        let dir = std::env::temp_dir().join(format!("phai-universal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (files, asked): (Files, Arc<Mutex<Vec<String>>>) = Default::default();
        let port = serve(files.clone(), asked.clone());
        let url: &'static str = Box::leak(format!("http://127.0.0.1:{port}/debian/").into_boxed_str());
        let keys: &'static [&'static str] = Box::leak(Box::new([key()]));
        let sources: &'static [Source] = Box::leak(Box::new([Source { name: "stable", url, suite: "dists/t", codename: "t", keys, words: true }]));
        Made { files, asked, family: Family { id: "made", name: "Made", way: phai_bundle::versions::Way::Debian, parts: &["main"], sources }, home: Home::at(&dir), dir }
    }

    /// Puts a list with these packages on the site.
    fn publish(&self, day: u32, debs: &[(&str, &str, &str, Vec<u8>)]) {
        let mut f = self.files.lock().unwrap();
        let mut list = String::new();
        for (name, version, needs, b) in debs {
            let file = format!("pool/{name}_{version}.deb");
            list += &format!("Package: {name}\nVersion: {version}\nDepends: {needs}\nInstalled-Size: 4\nDescription: {name}\nSize: {}\nSHA256: {}\nFilename: {file}\n\n", b.len(), hex(&Sha256::digest(b)));
            f.insert(format!("/debian/{file}"), b.clone());
        }
        let words = "---\nType: desktop-application\nID: shop\nPackage: shop\nName:\n  C: Shop\nSummary:\n  C: sells\nIcon:\n  cached:\n  - name: shop_shop.png\n";
        let icons = phai_gzip::gzip(&tar(&[("./shop_shop.png", PNG, 0o644), ("../out.png", PNG, 0o644)]));
        let mut sums = String::new();
        for (name, b) in [(format!("main/binary-{ARCH}/Packages.xz"), xz(list.as_bytes())), (format!("main/dep11/Components-{ARCH}.yml.xz"), xz(words.as_bytes())), ("main/dep11/icons-64x64.tar.gz".into(), icons)] {
            let h = hex(&Sha256::digest(&b));
            sums += &format!(" {h} {} {name}\n", b.len());
            f.insert(format!("/debian/dists/t/{}/by-hash/SHA256/{h}", name.rsplit_once('/').unwrap().0), b);
        }
        let r = format!("Origin: Made\nCodename: t\nVersion: 1\nDate: Sat, {day:02} Nov 2026 09:15:44 UTC\nSHA256:\n{sums}");
        f.insert("/debian/dists/t/InRelease".into(), signed(&r).into_bytes());
    }

    fn base(&self) -> Vec<(&'static str, &'static str, &'static str, Vec<u8>)> {
        let mut v: Vec<_> = phai_bundle::debian::always(phai_bundle::versions::Way::Debian).iter().map(|n| (*n, "1", "", deb(n, "1", "", ARCH, &[(&format!("./usr/share/{n}")[..], n.as_bytes(), 0o644)]))).collect();
        v.push(("libsell", "1", "", deb("libsell", "1", "", ARCH, &[("./usr/lib/libsell.so", &[1; 9000], 0o644)])));
        v.push(("shop", "1.0", "libsell (>= 1)", deb("shop", "1.0", "libsell", ARCH, &[("./usr/bin/shop", b"ELF one", 0o755), ("./usr/share/applications/shop.desktop", DESKTOP, 0o644), ("./usr/share/doc/a", b"", 0o644)])));
        v.push(("second", "3", "libsell", deb("second", "3", "libsell", ARCH, &[("./usr/bin/second-tool", b"ELF two", 0o755), ("./usr/lib/also.so", &[1; 9000], 0o644)])));
        v
    }

    fn refresh(&self) -> Result<(), Trouble> {
        lists::refresh(&self.home, &self.family, &|_| {}, &AtomicBool::new(false))
    }

    fn install(&self, what: What) -> Result<programs::Program, Trouble> {
        let i = lists::index(&self.home, &self.family)?;
        let p = plan(&self.home, &i, &what)?;
        let app = lists::apps(&self.home, &self.family)?.into_iter().find(|a| a.package == p.name);
        programs::install(&self.home, &self.family, &p, app.as_ref(), false, &|_| {}, &AtomicBool::new(false))
    }

    fn took(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap()).into_iter().filter(|p| p.contains("/pool/")).collect()
    }

    fn count(&self, d: &str) -> usize {
        std::fs::read_dir(self.home.data.join(d)).into_iter().flatten().count()
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn named(n: &str) -> What {
    What::Named(n.into())
}

#[test]
fn from_the_list_to_the_removal() {
    let m = Made::new("whole");
    assert!(matches!(m.install(named("shop")), Err(Trouble::NoLists)));
    m.publish(21, &m.base());
    m.refresh().unwrap();
    assert_eq!(lists::when(&m.home, &m.family), Some(20_261_121_091_544));
    m.took();

    let p = m.install(named("shop")).unwrap();
    assert_eq!((p.title(), &p.version[..], p.packages.len(), p.own, p.network), ("ร้าน", "1.0", 10, false, false));
    assert_eq!(m.took().len(), 10);
    let entry = std::fs::read_to_string(m.home.entries().join("phai-universal.shop.0.desktop")).unwrap();
    assert!(entry.contains("Exec=/usr/local/bin/phai-universal open shop 0 %F") && entry.contains("shop.0.png"), "{entry}");
    assert_eq!(std::fs::read(m.home.icons().join("shop.0.png")).unwrap(), PNG, "the family's picture, as its own has none");
    let (at, network, line) = start(&m.home, "shop", 0, &["/a b".into()]).unwrap();
    assert_eq!((network, line), (false, vec!["shop".to_owned(), "/a b".into()]));
    assert_eq!(std::fs::read(at.join("usr/bin/shop")).unwrap(), b"ELF one");
    assert!(start(&m.home, "shop", 1, &[]).is_err() && start(&m.home, "../shop", 0, &[]).is_err());

    // a second program brings only what is new, and one with no entry is a command
    let q = m.install(named("second")).unwrap();
    assert_eq!(m.took(), ["/debian/pool/second_3.deb"]);
    assert_eq!((&q.entries[0].argv[0][..], q.entries[0].terminal), ("second-tool", true));
    assert_eq!(installed(&m.home).len(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // one file for the pool, both boxes, and the same bytes under another name
        assert_eq!(std::fs::metadata(at.join("usr/lib/libsell.so")).unwrap().nlink(), 4);
    }

    // the same again: laid down anew without a byte brought; its own home stays
    let own = m.dir.join(".local/share/phai-boxes/shop/home");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("settings"), "x").unwrap();
    m.install(named("shop")).unwrap();
    assert!(m.took().is_empty() && own.join("settings").exists());
    programs::network(&m.home, "shop", true).unwrap();
    assert!(start(&m.home, "shop", 0, &[]).unwrap().1);

    // a newer library: the program that has it is told of, and its network stays as it was
    let mut all = m.base();
    all[8] = ("libsell", "1+sec1", "", deb("libsell", "1+sec1", "", ARCH, &[("./usr/lib/libsell.so", &[2; 9000], 0o644)]));
    m.publish(22, &all);
    m.refresh().unwrap();
    let i = lists::index(&m.home, &m.family).unwrap();
    let new = newer(&m.home, &m.family, &i);
    assert_eq!(new.iter().map(|n| &n.0.name[..]).collect::<Vec<_>>(), ["second", "shop"]);
    for (p, plan) in &new {
        programs::install(&m.home, &m.family, plan, None, p.network, &|_| {}, &AtomicBool::new(false)).unwrap();
    }
    assert!(newer(&m.home, &m.family, &i).is_empty());
    assert_eq!(std::fs::read(at.join("usr/lib/libsell.so")).unwrap(), [2; 9000]);
    assert!(start(&m.home, "shop", 0, &[]).unwrap().1);

    // open: by what its room was given, its own name whole and of the right way
    let proc = m.dir.join("proc");
    let runs = |pid: &str, environ: &[u8]| {
        std::fs::create_dir_all(proc.join(pid)).unwrap();
        std::fs::write(proc.join(pid).join("environ"), environ).unwrap();
        programs::is_open(&proc, "shop")
    };
    assert!(!programs::is_open(&proc, "shop"), "no /proc at all");
    for no in [&b""[..], b"HOME=/x\0PHAI_PROGRAM=phai-universal.shop.two.0\0", b"PHAI_PROGRAM=phai-universal.sho.0", b"PHAI_PROGRAM=phai-universal.shop.", b"X=PHAI_PROGRAM=phai-universal.shop.0"] {
        assert!(!runs("7", no), "{}", String::from_utf8_lossy(no));
    }
    assert!(!runs("self", b"PHAI_PROGRAM=phai-universal.shop.0"), "not a process");
    assert!(runs("8", b"A=1\0PHAI_PROGRAM=phai-universal.shop.1\0B=2\0"));

    // what was saved where the person does not look goes to their documents, whatever stands there by that name; what is the program's own does not
    for (at, what) in [("gaan.txt", "งาน"), ("raan/a.txt", "a"), (".config/set", "x"), ("Documents/x", "x")] {
        std::fs::create_dir_all(own.join(at).parent().unwrap()).unwrap();
        std::fs::write(own.join(at), what).unwrap();
    }
    std::fs::create_dir_all(own.join("empty")).unwrap();
    let title = programs::one(&m.home, "shop").unwrap().title().to_owned();
    let docs = m.home.home.join("Documents");
    std::fs::create_dir_all(docs.join(&title)).unwrap();
    let to = remove(&m.home, "shop").unwrap().unwrap();
    assert_eq!(to, docs.join(format!("{title} (2)")));
    let mut all: Vec<_> = std::fs::read_dir(&to).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    assert_eq!(all, ["gaan.txt", "raan", "settings"]);
    assert_eq!(std::fs::read_to_string(to.join("gaan.txt")).unwrap(), "งาน");
    assert!(!own.exists() && !at.exists() && !m.home.entries().join("phai-universal.shop.0.desktop").exists());
    assert_eq!(std::fs::read(m.home.boxes().join("second/usr/lib/libsell.so")).unwrap(), [2; 9000], "the other keeps what they shared");
    assert!(matches!(remove(&m.home, "shop"), Err(Trouble::Unknown(_))));
    assert_eq!(remove(&m.home, "second").unwrap(), None);
    for d in ["boxes", "programs", "packages", "icons"] {
        assert_eq!(m.count(d), 0, "{d}");
    }
    assert_eq!(std::fs::read_dir(m.home.entries()).unwrap().count(), 0);
    if cfg!(unix) {
        assert_eq!(m.count("pool"), 0);
    }
}

#[test]
fn a_list_not_signed_older_or_of_another_suite() {
    let m = Made::new("lists");
    m.publish(21, &m.base());
    m.refresh().unwrap();
    let forged = |r: Result<(), Trouble>| matches!(r, Err(Trouble::Web(phai_update::web::Trouble::Forged(_))));
    m.publish(20, &m.base());
    assert!(forged(m.refresh()), "an old one, signed");
    m.publish(22, &m.base());
    let at = "/debian/dists/t/InRelease".to_owned();
    let good = String::from_utf8(m.files.lock().unwrap()[&at].clone()).unwrap();
    m.files.lock().unwrap().insert(at.clone(), good.replace("Origin: Made", "Origin: Mode").into_bytes());
    assert!(forged(m.refresh()), "changed on the way");
    m.files.lock().unwrap().insert(at.clone(), signed("Codename: other\nDate: Sat, 25 Nov 2026 09:15:44 UTC\nSHA256:\n").into_bytes());
    assert!(forged(m.refresh()), "another suite's");
    m.files.lock().unwrap().insert(at.clone(), b"<html>".to_vec());
    assert!(forged(m.refresh()));
    m.files.lock().unwrap().insert(at, good.into_bytes());
    m.refresh().unwrap();
    // the picture's name that leads out of its folder was passed over
    assert!(!m.home.cache.join("made/stable/out.png").exists() && lists::icon(&m.home, &m.family, "shop_shop.png").is_some());
    assert!(Release::read("").files.is_empty());
    // one of its files cleared away since: as no list at all, and brought again
    let list = m.home.cache.join("made/stable/main.Packages.xz");
    std::fs::remove_file(&list).unwrap();
    assert!(lists::when(&m.home, &m.family).is_none() && matches!(lists::index(&m.home, &m.family), Err(Trouble::NoLists)));
    m.refresh().unwrap();
    assert!(lists::when(&m.home, &m.family).is_some() && list.is_file());
}

#[test]
fn what_goes_wrong_leaves_what_was_there() {
    let m = Made::new("wrong");
    let mut all = m.base();
    all.push(("lonely", "1", "nobody-has", deb("lonely", "1", "", ARCH, &[])));
    all.push(("words", "1", "", deb("words", "1", "", ARCH, &[("./usr/share/words", b"x", 0o644)])));
    m.publish(21, &all);
    m.refresh().unwrap();
    m.install(named("shop")).unwrap();
    assert!(matches!(m.install(named("lonely")), Err(Trouble::Lacks(l)) if l == ["nobody-has"]));
    assert!(matches!(m.install(named("words")), Err(Trouble::NoProgram(_))));
    assert!(matches!(m.install(named("no-such")), Err(Trouble::Unknown(_))));
    // stopped while a package comes, and between packages
    let i = lists::index(&m.home, &m.family).unwrap();
    let p = plan(&m.home, &i, &named("second")).unwrap();
    let stop = AtomicBool::new(false);
    let r = programs::install(&m.home, &m.family, &p, None, false, &|w| if matches!(w, Work::Placing(3, ..)) { stop.store(true, Ordering::Relaxed) }, &stop);
    assert!(matches!(r, Err(Trouble::Stopped)), "{r:?}");
    assert_eq!((m.count("boxes"), installed(&m.home).len()), (1, 1));
    // bytes that are not the ones signed for
    let mut bad = m.files.lock().unwrap()["/debian/pool/second_3.deb"].clone();
    let n = bad.len() / 2;
    bad[n] ^= 1;
    let _ = std::fs::remove_dir_all(m.home.cache.join("deb"));
    m.files.lock().unwrap().insert("/debian/pool/second_3.deb".into(), bad);
    assert!(matches!(m.install(named("second")), Err(Trouble::Web(phai_update::web::Trouble::Forged(_)))));
    // another is at it
    let lock = std::fs::File::options().read(true).write(true).open(m.home.data.join("lock")).unwrap();
    lock.lock().unwrap();
    assert!(matches!(remove(&m.home, "shop"), Err(Trouble::Busy)));
    drop(lock);
    assert_eq!((m.count("boxes"), installed(&m.home).len()), (1, 1));
    // a record broken by hand: not shown, and taken away all the same
    std::fs::write(m.home.programs().join("shop.json"), "{").unwrap();
    assert!(installed(&m.home).is_empty());
    remove(&m.home, "shop").unwrap();
    assert_eq!(m.count("boxes"), 0);
}

#[test]
fn a_file_of_the_persons_own() {
    let m = Made::new("own");
    m.publish(21, &m.base());
    m.refresh().unwrap();
    let put = |n: &str, b: Vec<u8>| {
        let f = m.dir.join(n);
        std::fs::write(&f, b).unwrap();
        What::File(f)
    };
    let one = [("./opt/mine/run", &b"ELF"[..], 0o755), ("./usr/share/applications/mine.desktop", b"[Desktop Entry]\nType=Application\nName=Mine\nExec=/opt/mine/run\nIcon=/opt/mine/none.png\n", 0o644)];
    let p = m.install(put("mine.deb", deb("mine", "2", "libsell", ARCH, &one))).unwrap();
    assert!(p.own && p.packages.len() == 10 && p.entries[0].argv == ["/opt/mine/run"]);
    assert!(newer(&m.home, &m.family, &lists::index(&m.home, &m.family).unwrap()).is_empty());
    assert!(matches!(m.install(put("arm.deb", deb("mine", "2", "", "s390x", &one))), Err(Trouble::Machine(a)) if a == "s390x"));
    assert!(matches!(m.install(put("no.deb", b"\xED\xAB\xEE\xDB0000000000000".to_vec())), Err(Trouble::Package(..))));
    // the family's own file, brought by hand, is the family's
    let shop = m.files.lock().unwrap()["/debian/pool/shop_1.0.deb"].clone();
    assert!(!m.install(put("shop.deb", shop)).unwrap().own);
    for n in ["mine", "shop"] {
        remove(&m.home, n).unwrap();
    }
}

#[test]
fn the_family_looked_at_last() {
    let d = std::env::temp_dir().join(format!("phai-universal-last-{}", std::process::id()));
    let h = Home::at(&d);
    assert_eq!(programs::last(&h).id, "debian");
    programs::remember(&h, &phai_universal::family::UBUNTU).unwrap();
    assert_eq!(programs::last(&h).id, "ubuntu");
    std::fs::write(h.data.join("family"), "gone\n").unwrap();
    assert_eq!(programs::last(&h).id, "debian", "one no longer among them");
    let _ = std::fs::remove_dir_all(&d);
}
