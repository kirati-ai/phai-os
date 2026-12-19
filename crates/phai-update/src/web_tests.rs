use super::*;
use crate::{make_with, releases::Release, Manifest, News};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const SEED: [u8; 32] = [9; 32];

fn keys() -> Vec<[u8; 32]> {
    vec![phai_crypto::ed25519::public_key(&SEED)]
}

fn news() -> News {
    News(vec![("th".into(), "ลาก่อนจอดำ | บูตแล้วเห็นภาพเลย".into()), ("th".into(), "เร็วขึ้น".into()), ("en".into(), "No black screen".into())])
}

/// An update of about `size` bytes that does not squeeze, and its release.
fn one(product: &str, version: &str, from: Option<&str>, size: usize) -> (Vec<u8>, Release) {
    let mut x = 1u64;
    let body: Vec<u8> = (0..size).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    let f = make_with(&SEED, product, version, from, "2026-12-19T09:00:00Z", news(), &[("usr/local/bin/phai".into(), 0o755, body)]).unwrap();
    let m: Manifest = crate::read(&f, &keys()).unwrap().manifest;
    let r = Release::of(&format!("phai-update-{product}-{version}.phu"), &f, &m);
    (f, r)
}

/// A small web server: each path's file, ranges kept (unless `whole`), the connection cut in the middle of the
/// first `cuts` parts. Gives its address and the ranges asked.
fn site(files: Vec<(String, Vec<u8>)>, whole: bool, cuts: usize) -> (Site, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        let mut cuts = cuts;
        for s in l.incoming().flatten() {
            let mut r = std::io::BufReader::new(s);
            loop {
                use std::io::BufRead;
                let (mut first, mut range) = (String::new(), None);
                if r.read_line(&mut first).unwrap_or(0) == 0 {
                    break;
                }
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
                        log.lock().unwrap().push(v.trim().to_string());
                    }
                }
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                let w = r.get_mut();
                let Some((_, f)) = files.iter().find(|(p, _)| *p == path) else {
                    let _ = w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnone");
                    continue;
                };
                let (head, body) = match range.filter(|_| !whole) {
                    Some((a, b)) => (format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r\n", f.len()), &f[a..=b]),
                    None => ("HTTP/1.1 200 OK\r\n".to_string(), &f[..]),
                };
                let _ = w.write_all(format!("{head}Content-Length: {}\r\n\r\n", body.len()).as_bytes());
                if range.is_some() && cuts > 0 {
                    cuts -= 1;
                    let _ = w.write_all(&body[..body.len() / 2]);
                    break;
                }
                let _ = w.write_all(body);
            }
        }
    });
    (Site::parse(&format!("http://127.0.0.1:{port}/updates/stable")).unwrap(), asked)
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phai-update-web-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_sites_address() {
    let s = Site::parse(URL).unwrap();
    assert_eq!((s.tls, s.host.as_str(), s.port, s.path.as_str()), (true, "phai-os.monrak.net", 443, "/updates/stable/"));
    assert_eq!(Site::parse("http://10.0.2.2:8099").unwrap().path, "/");
    for bad in ["", "ftp://x/", "https://", "https://a b/", "https://x:0/", "https://x:99999/", "https://u@x/", "https://x/../y", "https://x/a?b", "https://x/a\r\nb"] {
        assert_eq!(Site::parse(bad), None, "{bad}");
    }
}

#[test]
fn the_list_says_the_newest_and_what_is_new() {
    let list = |v: &[(&str, &str, Option<&str>)]| Releases { made: "2026-12-19T09:00:00Z".into(), list: v.iter().map(|(p, v, f)| one(p, v, *f, 50).1).collect() };
    let l = list(&[("desktop", "1.0.1", None), ("desktop", "1.0.10", None), ("desktop", "1.0.9", None), ("desktop", "1.2.0", Some("1.1.0")), ("server", "2.0.0", None)]);
    let signed = l.sign(&SEED).unwrap();
    let l = Releases::read(&signed, &keys()).unwrap();
    let n = l.newest("desktop", "1.0.0").unwrap();
    assert_eq!(n.version, "1.0.10", "by number, and not one this machine is too old for");
    assert_eq!(l.since(n, "1.0.1").iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["1.0.10", "1.0.9"]);
    assert_eq!(l.newest("desktop", "1.2.0"), None);
    assert_eq!(l.newest("server", "1.0.0").unwrap().version, "2.0.0");
    assert_eq!(n.news.of("th"), [("ลาก่อนจอดำ", "บูตแล้วเห็นภาพเลย"), ("เร็วขึ้น", "")]);
    assert_eq!((n.news.of("en").len(), n.news.of("ja")[0].0), (1, "No black screen"));
    // said to the desktop: the titles of both, and ไว้ทีหลัง for a week, for that version alone
    use crate::releases::{brief, later};
    let day = 86_400;
    let kept = later("1.0.10", 100 * day).unwrap();
    assert!(later("1.0 && x", 1).is_none());
    assert_eq!(brief(&l, "desktop", "1.0.1", "en", "", 0), "1.0.10\nnew\nNo black screen\nNo black screen\n");
    let state = |kept: &str, d: u64| brief(&l, "desktop", "1.0.1", "th", kept, d * day).lines().nth(1).unwrap().to_string();
    assert_eq!([state(&kept, 101), state(&kept, 107), state(&kept, 50), state("1.0.9 8640000", 101), state("what", 101)], ["later", "new", "new", "new", "new"]);
    assert_eq!(brief(&l, "desktop", "1.2.0", "th", "", 0), "");
    // every byte is under the signature, and only a trusted key's
    for i in (0..signed.len()).step_by(7) {
        let mut bad = signed.clone();
        bad[i] ^= 1;
        assert!(Releases::read(&bad, &keys()).is_err(), "byte {i}");
    }
    assert!(Releases::read(&l.sign(&[5; 32]).unwrap(), &keys()).is_err());
    // a list that names a file elsewhere is not made, nor read
    for name in ["../x.phu", "/etc/x.phu", ".phu", "a b.phu", "x.sh", "http://x/y.phu"] {
        let mut b = l.clone();
        b.list[0].file = name.into();
        assert!(b.sign(&SEED).is_err(), "{name}");
    }
    let mut b = l.clone();
    b.list[0].news.0.push(("th".into(), "a\nfile = x".into()));
    assert!(b.sign(&SEED).is_err());
}

#[test]
fn an_update_comes_whole_though_the_line_drops() {
    let (f, r) = one("desktop", "1.0.1", None, 5 << 20);
    let list = Releases { made: String::new(), list: vec![r.clone()] }.sign(&SEED).unwrap();
    let (s, asked) = site(vec![(format!("/updates/stable/{LIST}"), list), (format!("/updates/stable/{}", r.file), f.clone())], false, 1);
    assert_eq!(s.releases(&keys()).unwrap().list, vec![r.clone()]);
    let d = folder("drops");
    let heard = Mutex::new(Vec::new());
    let p = s.fetch(&r, &d, &|a, b| heard.lock().unwrap().push((a, b)), &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), f);
    let h = heard.into_inner().unwrap();
    assert!(h.len() >= 4 && h.windows(2).all(|w| w[0].0 <= w[1].0) && h.last() == Some(&(r.size, r.size)), "{h:?}");
    let n = asked.lock().unwrap().len();
    s.fetch(&r, &d, &|_, _| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(asked.lock().unwrap().len(), n, "there already: not fetched again");
    // stopped half way yesterday: goes on from there
    std::fs::rename(&p, d.join(format!("{}.part", r.file))).unwrap();
    std::fs::OpenOptions::new().write(true).open(d.join(format!("{}.part", r.file))).unwrap().set_len(3_000_000).unwrap();
    std::fs::write(d.join("phai-update-desktop-0.9.9.phu"), b"old").unwrap();
    s.fetch(&r, &d, &|_, _| {}, &AtomicBool::new(false)).unwrap();
    assert!(asked.lock().unwrap()[n].starts_with("3000000-"));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "older ones are not kept");
    // stopped by the person: what came stays
    let _ = std::fs::remove_file(&p);
    assert_eq!(s.fetch(&r, &d, &|_, _| {}, &AtomicBool::new(true)), Err(Trouble::Stopped));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_server_with_no_ranges_and_bytes_that_are_wrong() {
    let (f, r) = one("server", "1.0.1", None, 3 << 20);
    let (s, _) = site(vec![(format!("/updates/stable/{}", r.file), f.clone())], true, 0);
    let d = folder("whole");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("{}.part", r.file)), vec![0; 1000]).unwrap();
    assert_eq!(std::fs::read(s.fetch(&r, &d, &|_, _| {}, &AtomicBool::new(false)).unwrap()).unwrap(), f);
    // no list: a site that is closed
    assert!(matches!(s.releases(&keys()), Err(Trouble::Nothing(_))));
    // a file changed on the server is refused and not left behind
    let mut bad = f;
    bad[100] ^= 1;
    let (s, _) = site(vec![(format!("/updates/stable/{}", r.file), bad)], false, 0);
    let d = folder("bad");
    assert!(matches!(s.fetch(&r, &d, &|_, _| {}, &AtomicBool::new(false)), Err(Trouble::Forged(_))));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    // nobody there
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(matches!(Site::parse(&format!("http://127.0.0.1:{gone}/")).unwrap().releases(&keys()), Err(Trouble::Offline(_))));
}
