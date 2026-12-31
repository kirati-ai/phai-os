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
        let (cuts, files) = (std::sync::atomic::AtomicUsize::new(cuts), files);
        let (cuts, files, log) = (&cuts, &files, &log);
        // a line each: one asking may hold two
        std::thread::scope(|all| for s in l.incoming().flatten() { all.spawn(move || {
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
                if let Some(to) = f.strip_prefix(b"SENT ") {
                    let _ = w.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n", String::from_utf8_lossy(to).replace("SELF", &format!("127.0.0.1:{port}"))).as_bytes());
                    continue;
                }
                let (head, body) = match range.filter(|_| !whole) {
                    Some((a, b)) => (format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r\n", f.len()), &f[a..=b]),
                    None => ("HTTP/1.1 200 OK\r\n".to_string(), &f[..]),
                };
                let _ = w.write_all(format!("{head}Content-Length: {}\r\n\r\n", body.len()).as_bytes());
                if range.is_some() && cuts.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |c| c.checked_sub(1)).is_ok() {
                    let _ = w.write_all(&body[..body.len() / 2]);
                    break;
                }
                let _ = w.write_all(body);
            }
        }); });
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

#[test]
fn a_file_given_out_by_others() {
    let (body, d, never) = ((0..3u32 << 20).map(|i| (i % 251) as u8).collect::<Vec<u8>>(), folder("others"), AtomicBool::new(false));
    std::fs::create_dir_all(&d).unwrap();
    let sum = phai_crypto::Sha256::digest(&body);
    let sends = |to: &str| format!("SENT {to}").into_bytes();
    let of = |v: Vec<(&str, Vec<u8>)>| v.into_iter().map(|(p, b)| (p.to_string(), b)).collect::<Vec<_>>();
    // the same machine at another path, after one more hop and over a line that drops; one that goes round for ever; one with other bytes
    let (main, asked) = site(of(vec![
        ("/updates/stable/a%2Bb", sends("http://SELF/n/a%2Bb")), ("/n/a%2Bb", sends("http://SELF/m/a%2Bb")), ("/m/a%2Bb", body.clone()),
        ("/updates/stable/round", sends("http://SELF/updates/stable/round")), ("/updates/stable/bad", sends("http://SELF/m/bad")), ("/m/bad", vec![7; body.len()]),
    ]), false, 1);
    let bring = |way: &mut Way, file: &str| main.bring(way, &Wanted { file, size: body.len() as u64, sum: &sum }, &d.join("got"), &|_, _| {}, &never);
    // not asked to follow: the file is not there
    assert!(matches!(bring(&mut Way::default(), "a%2Bb"), Err(Trouble::Nothing(_))));
    let mut way = Way::sent_on();
    assert_eq!(bring(&mut way, "a%2Bb"), Ok(()));
    assert_eq!(std::fs::read(d.join("got")).unwrap(), body);
    // each part after the first asks where the file is, not where it was sent from
    assert_eq!(asked.lock().unwrap().len(), 1 + 3 + 3 + 1, "{:?}", asked.lock().unwrap());
    std::fs::remove_file(d.join("got")).unwrap();
    assert!(matches!(bring(&mut way, "round"), Err(Trouble::Nothing(_))));
    assert!(matches!(bring(&mut way, "bad"), Err(Trouble::Forged(_))));
    assert!(!d.join("got").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn where_a_site_may_send() {
    let (tls, plain) = (Site::parse("https://a.example.org/x/").unwrap(), Site::parse("http://a.example.org/x/").unwrap());
    let (s, f) = tls.sent("https://mirror.example.net:8443/leap/libstdc%2B%2B6-13.4%2Bgit1.rpm").unwrap();
    assert_eq!((s.tls, &s.host[..], s.port, &s.path[..], &f[..]), (true, "mirror.example.net", 8443, "/leap/", "libstdc%2B%2B6-13.4%2Bgit1.rpm"));
    assert!(plain.sent("http://mirror.example.net/f").is_some() && tls.sent("https://a.example.org/f?x=1").is_some());
    for no in [
        "http://mirror.example.net/f", "/f", "//mirror.example.net/f", "ftp://mirror.example.net/f", "https://192.168.1.1/f", "https://127.0.0.1/f", "https://localhost/f", "https://router/f", "https://printer.local/f",
        "https://nas.lan/f", "https://[::1]/f", "https://0x7f.1/f", "https://0x7f.0x1/f", "https://a@mirror.example.net/f", "https://mirror.example.net/../f", "https://mirror.example.net/", "https://mirror.example.net/a b", "https://mirror.example.net/a\r\nX: 1", "https:///f", "",
    ] {
        assert!(tls.sent(no).is_none(), "{no}");
    }
}
