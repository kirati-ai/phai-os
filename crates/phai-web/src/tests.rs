use super::*;

const CONF: &str = "# the office's sites\n[site intranet]\nname = intranet Intranet.Example.com.\nfolder = /srv/web/intranet/\n\n[site wiki]\npath = /wiki\nfolder = /srv/web/wiki\non = no\n\n[site home]\ndefault = yes\nfolder = /srv/web/home\n";

fn settings() -> Settings {
    Settings::parse(CONF).unwrap()
}

#[test]
fn the_settings_are_read() {
    let s = settings();
    assert_eq!(s.sites.len(), 3);
    assert_eq!(s.sites[0], Site { id: "intranet".into(), kind: Kind::Names(vec!["intranet".into(), "intranet.example.com".into()]), folder: "/srv/web/intranet".into(), pass: None, on: true, https_only: false, php: false });
    assert_eq!(s.sites[1].kind, Kind::Path("/wiki".into()));
    assert!(!s.sites[1].on);
    assert_eq!(s.sites[2].kind, Kind::Home);
    assert_eq!(Settings::parse("").unwrap(), Settings::default());
}

#[test]
fn every_wrong_line_is_said() {
    let lines = |t: &str| Settings::parse(t).unwrap_err().iter().map(|p| p.line).collect::<Vec<_>>();
    // a key before a section, an unknown key, a bad name, a system folder
    // (a is left with no name: its section line is said too)
    assert_eq!(lines("name = x\n[site a]\ncolour = red\nname = A_B\nfolder = /etc/x\n"), vec![1, 2, 3, 4, 5]);
    // two kinds, none, no folder
    assert_eq!(lines("[site a]\nname = a\npath = /a\nfolder = /srv/a\n[site b]\nfolder = /srv/b\n[site c]\nname = c\n"), vec![1, 5, 7]);
    // the same name, path or first page twice, the same section twice
    assert_eq!(lines("[site a]\nname = x\nfolder = /srv/a\n[site b]\nname = y x\nfolder = /srv/b\n"), vec![4]);
    assert_eq!(lines("[site a]\npath = /x\nfolder = /srv/a\n[site b]\npath = /x/\nfolder = /srv/b\n"), vec![4]);
    assert_eq!(lines("[site a]\ndefault = yes\nfolder = /srv/a\n[site b]\ndefault = yes\nfolder = /srv/b\n"), vec![4]);
    assert_eq!(lines("[site a]\nname = a\nfolder = /srv/a\n[site a]\nname = b\nfolder = /srv/b\n"), vec![4]);
    // /phai is the admin pages'; a section that is not a site
    assert_eq!(lines("[site a]\npath = /phai\nfolder = /srv/a\n"), vec![1, 2]);
    assert_eq!(lines("[web]\n"), vec![1, 1]);
    let p = Settings::parse("[site a]\nname = a\nfolder = /root/www\n").unwrap_err().into_iter().find(|p| p.line == 3).unwrap();
    assert!(p.th.contains("โฟลเดอร์") && p.en.contains("/root/www"), "{p:?}");
}

#[test]
fn which_folders_may_be_sites() {
    for ok in ["/srv/web/a", "/home/somchai/public", "/var/www", "/mnt/data/site/"] {
        assert!(folder_ok(ok), "{ok}");
    }
    for bad in ["srv/a", "/", "/etc", "/etc/x", "/root", "/proc/1", "/var/lib/phai", "/srv/../etc", "/srv/./a", "/home", "/var", "/srv", "/usr/share", "/sys"] {
        assert!(!folder_ok(bad), "{bad}");
    }
}

#[test]
fn paths_are_made_plain_or_refused() {
    assert_eq!(clean_path("/").as_deref(), Some("/"));
    assert_eq!(clean_path("/a//b/").as_deref(), Some("/a/b/"));
    assert_eq!(clean_path("/%E0%B9%84%E0%B8%9C%E0%B9%88.html").as_deref(), Some("/ไผ่.html"));
    for bad in ["a", "/../etc/passwd", "/a/%2e%2e/b", "/a/./b", "/a%00", "/a%5c..%5cb", "/%ff"] {
        assert_eq!(clean_path(bad), None, "{bad}");
    }
}

#[test]
fn the_host_field_is_read() {
    assert_eq!(host_of(Some("Intranet.Home.Arpa:80")).as_deref(), Some("intranet.home.arpa"));
    assert_eq!(host_of(Some("office-srv.")).as_deref(), Some("office-srv"));
    assert_eq!(host_of(Some("[fe80::1]:8080")).as_deref(), Some("[fe80::1]"));
    assert_eq!(host_of(Some("192.168.1.2")).as_deref(), Some("192.168.1.2"));
    assert_eq!(host_of(Some("  ")), None);
    assert_eq!(host_of(None), None);
}

#[test]
fn each_request_finds_its_site() {
    let s = settings();
    let r = |host: &str, path: &str| route(&s, "home.arpa", Some(host), path);
    let file = |r: Route, id: &str, rest: &str| matches!(r, Route::File(site, p) if site.id == id && p == rest);
    // by its name, short, in the office's domain, or whole
    assert!(file(r("intranet", "/a.html"), "intranet", "/a.html"));
    assert!(file(r("intranet.home.arpa", "/"), "intranet", "/"));
    assert!(file(r("intranet.example.com", "/x/"), "intranet", "/x/"));
    assert!(!file(r("intranet.other.org", "/"), "intranet", "/"));
    // /phai/ is the admin pages' on every name
    assert_eq!(r("intranet", "/phai/"), Route::Phai);
    assert_eq!(r("office-srv", "/phai"), Route::Phai);
    assert_eq!(r("office-srv", "/%70hai/x"), Route::Phai);
    assert!(!matches!(r("office-srv", "/phaix"), Route::Phai));
    // a path: stopped; without its slash
    assert!(matches!(r("office-srv", "/wiki/a"), Route::Off(site) if site.id == "wiki"));
    assert_eq!(r("192.168.1.2", "/wiki"), Route::Slash("/wiki/".into()));
    // everything else: the first page
    assert!(file(r("office-srv", "/"), "home", "/"));
    assert!(file(r("10.0.0.1", "/wikipedia"), "home", "/wikipedia"));
    assert_eq!(r("x", "/../a"), Route::Bad);
    assert!(file(route(&s, "home.arpa", None, "/"), "home", "/"));
    // with no first page: the list of sites, or nothing
    let none = Settings::parse("[site a]\nname = a\nfolder = /srv/a\n").unwrap();
    assert_eq!(route(&none, "home.arpa", Some("office-srv"), "/"), Route::Welcome);
    assert_eq!(route(&none, "home.arpa", Some("office-srv"), "/x"), Route::NotFound);
}

#[test]
fn phai_dns_answers_the_names_of_the_sites_that_are_on() {
    let s = Settings::parse("[site a]\nname = intranet erp.home.arpa www.example.com\nfolder = /srv/a\n[site b]\nname = stopped\nfolder = /srv/b\non = no\n[site c]\nname = Erp.Other.Org\nfolder = /srv/c\n").unwrap();
    // a stopped site still holds its name (it answers that it is stopped)
    assert!(Settings::parse("[site a]\nname = x\nfolder = /srv/a\non = no\n[site b]\nname = x\nfolder = /srv/b\n").is_err());
    assert_eq!(dns_names(&s, "home.arpa"), vec!["intranet".to_string(), "erp".to_string()]);
    assert_eq!(office_domain("# x\ndomain = Office.Lan.\n", "domain = other"), "office.lan");
    assert_eq!(office_domain("forward = 1.1.1.1\n", "domain = other"), "other");
    assert_eq!(office_domain("", ""), "home.arpa");
}

#[test]
fn files_are_found_only_inside_their_folder() {
    let root = std::env::temp_dir().join(format!("phai-web-find-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let site = root.join("site");
    std::fs::create_dir_all(site.join("docs")).unwrap();
    std::fs::create_dir_all(site.join("empty")).unwrap();
    std::fs::create_dir_all(site.join(".git")).unwrap();
    std::fs::write(site.join("index.html"), "home").unwrap();
    std::fs::write(site.join("docs/index.htm"), "docs").unwrap();
    std::fs::write(site.join("a.css"), "a").unwrap();
    std::fs::write(site.join(".git/config"), "secret").unwrap();
    std::fs::write(root.join("outside.txt"), "outside").unwrap();
    let f = |rest: &str| find(&site, rest);
    let real = site.canonicalize().unwrap();
    assert_eq!(f("/"), Found::File(real.join("index.html")));
    assert_eq!(f("/docs/"), Found::File(real.join("docs").join("index.htm")));
    assert_eq!(f("/docs"), Found::Slash);
    assert_eq!(f("/a.css"), Found::File(real.join("a.css")));
    assert_eq!(f("/empty/"), Found::NotFound);
    assert_eq!(f("/.git/config"), Found::NotFound);
    assert_eq!(f("/missing.html"), Found::NotFound);
    assert_eq!(find(&root.join("nowhere"), "/"), Found::NotFound);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside.txt"), site.join("out.txt")).unwrap();
        assert_eq!(f("/out.txt"), Found::NotFound);
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn types_by_ending() {
    assert_eq!(mime("/a/INDEX.HTML"), "text/html; charset=utf-8");
    assert_eq!(mime("/v.mp4"), "video/mp4");
    assert_eq!(mime("/noext"), "application/octet-stream");
    assert_eq!(mime("/a.tar.gz"), "application/gzip");
}

#[test]
fn http_dates_are_read() {
    assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784111777));
    assert_eq!(parse_http_date(&phai_http::date::imf_fixdate(1_800_000_000)), Some(1_800_000_000));
    for bad in ["Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994", "Sun, 06 Nov 1994 08:49:37 UTC", "Sun, 32 Nov 1994 08:49:37 GMT", ""] {
        assert_eq!(parse_http_date(bad), None, "{bad}");
    }
}

#[test]
fn ranges_of_bytes() {
    assert_eq!(byte_range("bytes=0-99", 1000), Some(Ok((0, 99))));
    assert_eq!(byte_range("bytes=900-", 1000), Some(Ok((900, 999))));
    assert_eq!(byte_range("bytes=900-5000", 1000), Some(Ok((900, 999))));
    assert_eq!(byte_range("bytes=-100", 1000), Some(Ok((900, 999))));
    assert_eq!(byte_range("bytes=-5000", 1000), Some(Ok((0, 999))));
    assert_eq!(byte_range("bytes=1000-", 1000), Some(Err(())));
    assert_eq!(byte_range("bytes=-0", 1000), Some(Err(())));
    assert_eq!(byte_range("bytes=0-", 0), Some(Err(())));
    // not one range of bytes: the whole file
    for not in ["bytes=0-1,5-6", "items=0-1", "bytes=5-1", "bytes=a-b", "bytes=-", "bytes=1-2-3"] {
        assert_eq!(byte_range(not, 1000), None, "{not}");
    }
}

#[test]
fn a_file_is_planned() {
    let mtime = 1_800_000_000u64;
    let etag = format!("\"{:x}-{:x}\"", 1000, mtime);
    let ask = |fields: Vec<(&'static str, String)>| plan(&move |n| fields.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()), "/v.mp4", 1000, mtime);
    let whole = ask(vec![]);
    assert_eq!((whole.status, whole.start, whole.len), (200, 0, 1000));
    assert!(whole.headers.contains(&("ETag".into(), etag.clone())));
    assert!(whole.headers.contains(&("Content-Type".into(), "video/mp4".into())));
    // the asker has it
    assert_eq!(ask(vec![("if-none-match", format!("W/\"x\", {etag}"))]).status, 304);
    assert_eq!(ask(vec![("if-none-match", "\"other\"".into()), ("if-modified-since", phai_http::date::imf_fixdate(mtime))]).status, 200);
    assert_eq!(ask(vec![("if-modified-since", phai_http::date::imf_fixdate(mtime))]).status, 304);
    assert_eq!(ask(vec![("if-modified-since", phai_http::date::imf_fixdate(mtime - 1))]).status, 200);
    // a part, a part of the same file only, a part past the end
    let part = ask(vec![("range", "bytes=10-19".into())]);
    assert_eq!((part.status, part.start, part.len), (206, 10, 10));
    assert!(part.headers.contains(&("Content-Range".into(), "bytes 10-19/1000".into())));
    assert_eq!(ask(vec![("range", "bytes=10-19".into()), ("if-range", etag.clone())]).status, 206);
    assert_eq!(ask(vec![("range", "bytes=10-19".into()), ("if-range", "\"old\"".into())]).status, 200);
    let past = ask(vec![("range", "bytes=2000-".into())]);
    assert_eq!((past.status, past.len), (416, 0));
    assert!(past.headers.contains(&("Content-Range".into(), "bytes */1000".into())));
}

#[test]
fn the_days_numbers_stay_small() {
    let mut s = Stats::default();
    s.record(100, "a", "/", 200, 10, 5);
    s.record(100, "a", "/x", 200, 20, 50);
    s.record(100, "a", "/", 304, 0, 1);
    s.record(100, "a", "/nope", 404, 30, 1);
    s.record(100, "a", "/boom", 500, 30, 900);
    let d = &s.sites["a"];
    assert_eq!((d.requests, d.missing, d.errors, d.bytes), (5, 1, 1, 90));
    assert_eq!((d.slow_ms, d.slow_path.as_str()), (50, "/x"));
    assert_eq!(Stats::top(d, 10), vec![("/".to_string(), 2), ("/x".to_string(), 1)]);
    // thousands of paths: only TOP_MAX are kept, the ones kept still counted
    for i in 0..5000 {
        s.record(100, "a", &format!("/p{i}"), 200, 0, 0);
    }
    s.record(100, "a", "/", 200, 0, 0);
    assert_eq!(s.sites["a"].top.len(), TOP_MAX);
    assert_eq!(s.sites["a"].top["/"], 3);
    // the written numbers read back; a new day starts again
    let back = Stats::from_json(&s.to_json());
    assert_eq!(back.day, 100);
    assert_eq!(back.sites["a"].requests, s.sites["a"].requests);
    assert_eq!(Stats::top(&back.sites["a"], 1), vec![("/".to_string(), 3)]);
    s.record(101, "b", "/", 200, 1, 1);
    assert_eq!(s.sites.keys().collect::<Vec<_>>(), vec!["b"]);
    assert_eq!(Stats::from_json("not json"), Stats::default());
}

#[test]
fn log_lines_are_one_line_of_six_fields() {
    let (day, when) = local(1_800_000_000, 7 * 3600);
    assert_eq!(when, "2027-01-15 15:00:00");
    assert_eq!(day, (1_800_000_000 + 7 * 3600) / 86400);
    let l = log_line(&when, "192.168.1.5", "GET", "/a b\r\nInjected: yes", 200, 12, 3);
    assert_eq!(l, "2027-01-15 15:00:00 192.168.1.5 GET /a_b__Injected:_yes 200 12 3ms\n");
    assert_eq!(l.lines().count(), 1);
    assert!(log_line(&when, "x", "GET", &"a".repeat(5000), 200, 0, 0).len() < 400);
}

#[test]
fn the_servers_own_pages() {
    let w = welcome("office-srv", "home.arpa", &settings());
    assert!(w.contains("http://intranet.home.arpa/") && w.contains("หน้าจัดการเครื่อง"));
    assert!(!w.contains("/wiki/"), "a stopped site is not listed");
    let empty = welcome("<srv>", "home.arpa", &Settings::default());
    assert!(empty.contains("ยังไม่มีเว็บไซต์") && empty.contains("&lt;srv&gt;"));
    assert!(error_page(404).contains("ไม่พบหน้านี้"));
    assert!(error_page(503).contains("ปิดอยู่"));
    assert!(starter_page("intranet").contains("พร้อมแล้ว"));
}

#[test]
fn phai_web_changes_one_site_and_keeps_the_rest() {
    let s = settings();
    // a new site at the end, under the others
    let mut more = Site { id: "erp".into(), kind: Kind::Names(vec!["erp".into()]), folder: "/srv/web/erp".into(), pass: None, on: true, https_only: false, php: false };
    let t = set_site(CONF, &more);
    assert!(t.starts_with("# the office's sites\n[site intranet]\n"));
    assert!(t.ends_with("folder = /srv/web/home\n\n[site erp]\nname = erp\nfolder = /srv/web/erp\n"), "{t}");
    assert_eq!(Settings::parse(&t).unwrap().sites.len(), 4);
    // changed in place, its comments kept
    let commented = t.replace("[site erp]\n", "[site erp]\n# for accounts\n");
    more.on = false;
    more.kind = Kind::Path("/erp".into());
    let t2 = set_site(&commented, &more);
    assert!(t2.contains("[site erp]\npath = /erp\nfolder = /srv/web/erp\non = no\n# for accounts\n"), "{t2}");
    let wiki = Site { on: true, ..s.sites[1].clone() };
    let t3 = set_site(&t2, &wiki);
    assert!(t3.contains("[site wiki]\npath = /wiki\nfolder = /srv/web/wiki\n\n[site home]"), "{t3}");
    assert!(Settings::parse(&t3).unwrap().site("wiki").unwrap().on);
    // removed, nothing else touched
    let t4 = remove_site(&t3, "wiki");
    assert_eq!(Settings::parse(&t4).unwrap().sites.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["intranet", "home", "erp"]);
    assert!(!t4.contains("\n\n\n"));
    assert_eq!(remove_site(&t4, "nothing"), t4);
    // a first file
    let first = set_site("", &more);
    assert!(first.starts_with("# Phai Web"));
    assert!(Settings::parse(&first).is_ok());
}

/// ว2: `pass` in place of `folder`, read, checked and written back.
#[test]
fn a_site_that_passes_requests_on() {
    let t = "[site desk]\nname = desk\npass = http://localhost:7070/\n\n[site api]\npath = /api\npass = [::1]:9000\n";
    let s = Settings::parse(t).unwrap();
    assert_eq!(s.sites[0].pass.as_deref(), Some("127.0.0.1:7070"));
    assert_eq!(s.sites[0].folder, "");
    assert_eq!(s.sites[1].pass.as_deref(), Some("[::1]:9000"));
    assert_eq!(set_site("", &s.sites[0]).lines().filter(|l| l.starts_with("pass") || l.starts_with("folder")).collect::<Vec<_>>(), vec!["pass = 127.0.0.1:7070"]);
    // another machine of the office, any port but this machine's own web and phaid's
    assert_eq!(pass_ok("192.168.50.20:8080").as_deref(), Some("192.168.50.20:8080"));
    for bad in ["127.0.0.1:80", "localhost:8180", "[::1]:443", "0.0.0.0:3000", "255.255.255.255:1", "224.0.0.1:80", "erp.example.com:80", "127.0.0.1", "127.0.0.1:0", "127.0.0.1:70000", "http://127.0.0.1:3000/app"] {
        assert_eq!(pass_ok(bad), None, "{bad}");
    }
    // a folder and pass, or neither: said in Thai
    let both = Settings::parse("[site x]\nname = x\nfolder = /srv/web/x\npass = 127.0.0.1:3000\n").unwrap_err();
    assert!(both[0].th.contains("อย่างเดียว"));
    let neither = Settings::parse("[site x]\nname = x\n").unwrap_err();
    assert!(neither[0].th.contains("โปรแกรมที่ส่งต่อให้"));
    let wrong = Settings::parse("[site x]\nname = x\npass = 127.0.0.1:80\n").unwrap_err();
    assert!(wrong.iter().any(|p| p.line == 3 && p.th.contains("127.0.0.1:80")));
}

/// Requests to a passing site are routed to it, below its path; stopped, it is Off as any site.
#[test]
fn passing_sites_are_routed() {
    let mut s = Settings::parse("[site desk]\nname = desk\npass = 127.0.0.1:7070\n\n[site api]\npath = /api\npass = 127.0.0.1:9000\n").unwrap();
    assert!(matches!(route(&s, "home.arpa", Some("desk.home.arpa"), "/a/b"), Route::Pass(site, rest) if site.id == "desk" && rest == "/a/b"));
    assert!(matches!(route(&s, "home.arpa", Some("office-srv"), "/api/v1/x"), Route::Pass(site, rest) if site.id == "api" && rest == "/v1/x"));
    assert_eq!(route(&s, "home.arpa", Some("office-srv"), "/api"), Route::Slash("/api/".into()));
    assert_eq!(route(&s, "home.arpa", Some("desk"), "/phai/"), Route::Phai, "/phai/ stays the admin pages'");
    s.sites[0].on = false;
    assert!(matches!(route(&s, "home.arpa", Some("desk"), "/"), Route::Off(_)));
}

/// The target the program is asked: the request's own; a path site's path taken off.
#[test]
fn the_target_passed_on() {
    let s = Settings::parse("[site desk]\nname = desk\npass = 127.0.0.1:7070\n\n[site api]\npath = /api\npass = 127.0.0.1:9000\n").unwrap();
    assert_eq!(pass_target(&s.sites[0], "/a%20b/c", "x=1&y=%2F", "/a b/c"), "/a%20b/c?x=1&y=%2F", "encoding kept");
    assert_eq!(pass_target(&s.sites[1], "/api/v1/x", "", "/v1/x"), "/v1/x");
    assert_eq!(pass_target(&s.sites[1], "/api/", "q", "/"), "/?q");
    // the site's path sent encoded: the cleaned rest, encoded again
    assert_eq!(pass_target(&s.sites[1], "/%61pi/a%20b", "", "/a b"), "/a%20b");
}

fn head_of(t: &str) -> (String, Vec<(String, String)>) {
    let mut r = t.as_bytes();
    let req = phai_http::read_request_head(&mut r, &phai_http::Limits::default()).unwrap().unwrap();
    (req.target.clone(), req.headers)
}

/// The head passed on: this connection's fields gone, Host kept, who asked said by this server
/// only, Via marked, the body framed; a request that has been here before: 508.
#[test]
fn the_head_passed_on() {
    let s = Settings::parse("[site api]\npath = /api\npass = 127.0.0.1:9000\n").unwrap();
    let (_, h) = head_of("POST /api/x HTTP/1.1\r\nHost: office-srv\r\nConnection: keep-alive, X-Secret\r\nX-Secret: 1\r\nKeep-Alive: 5\r\nX-Forwarded-For: 6.6.6.6\r\nCookie: a=b\r\nExpect: 100-continue\r\nContent-Length: 3\r\nUser-Agent: t\r\n\r\n");
    let out = pass_head("POST", "/x", &h, "192.168.50.100", Some("office-srv"), &s.sites[0], "office-srv", phai_http::Framing::Length(3), false, false).unwrap();
    let mut r = out.as_bytes();
    let req = phai_http::read_request_head(&mut r, &phai_http::Limits::default()).unwrap().unwrap();
    assert_eq!((req.method.as_str(), req.target.as_str()), ("POST", "/x"));
    assert_eq!(req.header("host"), Some("office-srv"));
    assert_eq!(req.header("x-secret"), None, "named in Connection");
    assert_eq!(req.header("keep-alive"), None);
    assert_eq!(req.header("expect"), None, "phai-web answers 100-continue itself");
    assert_eq!(req.header("x-forwarded-for"), Some("192.168.50.100"), "the asker's own X-Forwarded-For dropped");
    assert_eq!(req.headers.iter().filter(|(n, _)| n == "x-forwarded-for").count(), 1);
    assert_eq!(req.header("forwarded"), Some("for=192.168.50.100;host=\"office-srv\";proto=http"));
    assert_eq!(req.header("x-forwarded-prefix"), Some("/api"));
    assert_eq!(req.header("via"), Some("1.1 office-srv (Phai Web)"));
    assert_eq!(req.header("content-length"), Some("3"));
    assert_eq!(req.header("connection"), Some("close"));
    assert_eq!(req.header("cookie"), Some("a=b"));
    assert_eq!(req.header("user-agent"), Some("t"));
    // WebSocket: the Upgrade asked for is passed on with it
    let (_, h) = head_of("GET /api/ws HTTP/1.1\r\nHost: office-srv\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: abc\r\nSec-WebSocket-Version: 13\r\n\r\n");
    let out = pass_head("GET", "/ws", &h, "::1", None, &s.sites[0], "office-srv", phai_http::Framing::None, false, true).unwrap();
    assert!(out.contains("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"), "{out}");
    assert!(out.to_ascii_lowercase().contains("\r\nsec-websocket-key: abc\r\n") && out.contains("for=\"[::1]\""), "{out}");
    // round and round: 508
    let (_, h) = head_of("GET / HTTP/1.1\r\nHost: x\r\nVia: 1.1 other, 1.1 office-srv (Phai Web)\r\n\r\n");
    assert_eq!(pass_head("GET", "/", &h, "1.2.3.4", None, &s.sites[0], "office-srv", phai_http::Framing::None, false, false), Err(508));
    let (_, h) = head_of(&format!("GET / HTTP/1.1\r\nHost: x\r\nVia: {}\r\n\r\n", (0..8).map(|i| format!("1.1 p{i}")).collect::<Vec<_>>().join(", ")));
    assert_eq!(pass_head("GET", "/", &h, "1.2.3.4", None, &s.sites[0], "office-srv", phai_http::Framing::None, false, false), Err(508));
    let (_, h) = head_of("GET / HTTP/1.1\r\nHost: x\r\nVia: 1.1 other\r\n\r\n");
    assert!(pass_head("GET", "/", &h, "1.2.3.4", None, &s.sites[0], "office-srv", phai_http::Framing::None, false, false).unwrap().contains("Via: 1.1 other, 1.1 office-srv (Phai Web)\r\n"));
}

/// WebSocket and nothing else changes a connection: h2c, a list, two fields, HTTP/1.0, a body, no
/// `Connection: upgrade` are ordinary requests, their Upgrade never passed on (what a tunnel would
/// hide from this server: requests to any path, an X-Forwarded-For of the asker's own).
#[test]
fn only_websocket_changes_a_connection() {
    let site = &Settings::parse("[site api]\npath = /api\npass = 127.0.0.1:9000\n").unwrap().sites[0];
    let want = |t: &str| {
        let req = phai_http::read_request_head(&mut t.as_bytes(), &phai_http::Limits::default()).unwrap().unwrap();
        let ws = wants_websocket(&req);
        let out = pass_head(&req.method, "/", &req.headers, "1.2.3.4", None, site, "s", phai_http::request_framing(&req).unwrap(), false, ws).unwrap().to_ascii_lowercase();
        assert_eq!(out.contains("\r\nupgrade:"), ws, "{out}");
        assert_eq!(out.contains("\r\nconnection: close\r\n"), !ws, "{out}");
        assert!(!out.contains("h2c") && !out.contains("http2-settings"), "{out}");
        ws
    };
    assert!(want("GET / HTTP/1.1\r\nHost: x\r\nConnection: keep-alive, Upgrade\r\nUpgrade: WebSocket\r\n\r\n"));
    assert!(want("GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nContent-Length: 0\r\n\r\n"));
    for t in [
        "GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: foo\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: h2c\r\nHTTP2-Settings: AAMA\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket, h2c\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nUpgrade: h2c\r\n\r\n",
        "GET / HTTP/1.0\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nContent-Length: 2\r\n\r\nab",
        "GET / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
    ] {
        assert!(!want(t), "{t}");
    }
    let up = |v: &[&str]| agreed(&v.iter().map(|v| ("upgrade".to_string(), v.to_string())).collect::<Vec<_>>());
    assert!(up(&["websocket"]) && up(&["WebSocket"]));
    assert!(!up(&[]) && !up(&["h2c"]) && !up(&["websocket, h2c"]) && !up(&["websocket", "h2c"]));
}

/// Names that a program reading them as CGI does would take for this server's own.
#[test]
fn a_name_that_passes_for_ours_is_not_passed_on() {
    let site = &Settings::parse("[site api]\npath = /api\npass = 127.0.0.1:9000\n").unwrap().sites[0];
    let (_, h) = head_of("GET / HTTP/1.1\r\nHost: x\r\nX_Forwarded_For: 6.6.6.6\r\nX-Forwarded_Proto: evil\r\nX.Forwarded.Host: evil\r\nTransfer_Encoding: evil\r\nContent_Length: 9\r\nProxy: http://evil\r\nMy_Own: kept\r\nX-Real-Thing: kept\r\n\r\n");
    let out = pass_head("GET", "/", &h, "1.2.3.4", None, site, "s", phai_http::Framing::None, false, false).unwrap();
    assert!(!out.contains("evil") && !out.contains("6.6.6.6") && !out.to_ascii_lowercase().contains("content_length"), "{out}");
    assert_eq!(out.matches("kept").count(), 2, "the program's own names, `_` too, stay: {out}");
}

/// The program's answer's fields going back: its connection's and its framing's gone.
#[test]
fn the_answer_passed_back() {
    let h = vec![("content-type".to_string(), "text/html".to_string()), ("connection".to_string(), "close, X-Mine".to_string()), ("x-mine".to_string(), "1".to_string()), ("transfer-encoding".to_string(), "chunked".to_string()), ("set-cookie".to_string(), "s=1".to_string()), ("set-cookie".to_string(), "t=2".to_string()), ("date".to_string(), "x".to_string()), ("content-length".to_string(), "9".to_string())];
    assert_eq!(pass_back(&h), vec![("Content-Type".to_string(), "text/html".to_string()), ("Set-Cookie".to_string(), "s=1".to_string()), ("Set-Cookie".to_string(), "t=2".to_string())]);
    assert!(pass_error_page(502, "127.0.0.1:7070").contains("127.0.0.1:7070"));
    assert!(pass_error_page(508, "x").contains("วนกลับ"));
}

/// The audit's 11: a folder's `/` added never makes a Location to another host.
#[test]
fn a_folder_redirect_stays_on_this_host() {
    assert_eq!(folder_location("/docs"), "/docs/");
    assert_eq!(folder_location("//evil.example/docs"), "/evil.example/docs/");
    assert_eq!(folder_location("///evil.example"), "/evil.example/");
    assert_eq!(folder_location("/%E0%B9%84%E0%B8%9C%E0%B9%88"), "/%E0%B9%84%E0%B8%9C%E0%B9%88/");
    assert!(!folder_location("//x").starts_with("//"));
}

/// Stage ว4: `https = only` read and written back; a wrong value said; over HTTPS the program is
/// told so; where HTTP is sent (the port dropped, a Host that is no name never repeated).
#[test]
fn https_only_and_where_http_goes() {
    let s = Settings::parse("[site erp]\nname = erp\nfolder = /srv/web/erp\nhttps = only\n\n[site wiki]\npath = /wiki\nfolder = /srv/web/wiki\nhttps = yes\n").unwrap();
    assert!(s.sites[0].https_only && !s.sites[1].https_only);
    assert_eq!(Settings::parse("[site a]\nname = a\nfolder = /srv/a\nhttps = always\n").unwrap_err()[0].line, 4);
    let written = set_site("", &s.sites[0]);
    assert!(written.contains("[site erp]\nname = erp\nfolder = /srv/web/erp\nhttps = only\n"), "{written}");
    assert_eq!(Settings::parse(&written).unwrap().sites[0], s.sites[0]);
    assert!(!set_site("", &s.sites[1]).contains("https"));
    // the route knows its site; the server's own pages have none
    assert_eq!(route(&s, "home.arpa", Some("erp.home.arpa"), "/a").site().map(|x| x.id.as_str()), Some("erp"));
    assert!(route(&s, "home.arpa", Some("x"), "/").site().is_none());
    // where HTTP goes
    assert_eq!(https_location(Some("erp"), "office-srv", "/a?b=1"), "https://erp/a?b=1");
    assert_eq!(https_location(host_of(Some("erp.home.arpa:8080")).as_deref(), "office-srv", "/"), "https://erp.home.arpa/");
    assert_eq!(https_location(host_of(Some("[fd00::1]:80")).as_deref(), "office-srv", "/x"), "https://[fd00::1]/x");
    assert_eq!(https_location(Some("192.168.50.1"), "office-srv", "/"), "https://192.168.50.1/");
    assert_eq!(https_location(Some("evil.com/@x"), "office-srv", "/"), "https://office-srv/");
    assert_eq!(https_location(None, "office-srv", "*"), "https://office-srv/");
    // the program is told the request came over HTTPS
    let (_, h) = head_of("GET / HTTP/1.1\r\nHost: erp\r\n\r\n");
    let out = pass_head("GET", "/", &h, "192.168.50.100", Some("erp"), &s.sites[0], "office-srv", phai_http::Framing::None, true, false).unwrap();
    assert!(out.contains("X-Forwarded-Proto: https\r\n") && out.contains(";proto=https\r\n"), "{out}");
}

/// Stage ว3: `php = yes` read and written back, refused for a site that passes on; FastCGI's
/// records and name-value pairs as the specification gives them (lengths of 1 and 4 bytes,
/// padding to 8, a stream cut at 65535); the CGI head (Status, Location, LF alone, a bad head).
#[test]
fn fastcgi_and_php_settings() {
    use crate::fastcgi::*;
    let s = Settings::parse("[site erp]\nname = erp\nfolder = /srv/web/erp/public\nphp = yes\n").unwrap();
    assert!(s.sites[0].php && wants_php(&s));
    assert!(set_site("", &s.sites[0]).contains("folder = /srv/web/erp/public\nphp = yes\n"));
    assert_eq!(Settings::parse(&set_site("", &s.sites[0])).unwrap().sites[0], s.sites[0]);
    assert!(Settings::parse("[site a]\nname = a\npass = 127.0.0.1:3000\nphp = yes\n").is_err());
    assert!(Settings::parse("[site a]\nname = a\nfolder = /srv/a\nphp = maybe\n").is_err());
    let off = Settings::parse("[site erp]\nname = erp\nfolder = /srv/web/erp\nphp = yes\non = no\n").unwrap();
    assert!(!wants_php(&off), "a stopped PHP site needs no PHP-FPM");
    // records
    let r = record(PARAMS, b"abc");
    assert_eq!(r, [1, 4, 0, 1, 0, 3, 5, 0, b'a', b'b', b'c', 0, 0, 0, 0, 0]);
    assert_eq!(record(STDIN, &[]), [1, 5, 0, 1, 0, 0, 0, 0]);
    assert_eq!(begin(), [1, 1, 0, 1, 0, 8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let big = vec![7u8; MAX + 10];
    let st = stream(STDIN, &big);
    let mut rd = &st[..];
    let (k1, a) = read_record(&mut rd).unwrap();
    let (k2, b) = read_record(&mut rd).unwrap();
    assert_eq!((k1, a.len(), k2, b.len(), rd.len()), (STDIN, MAX, STDIN, 10, 0));
    // pairs: a long value takes four bytes of length with the top bit
    let long = "x".repeat(200);
    let p = pairs(&[("A".into(), "1".into()), ("LONG".into(), long.clone())]);
    assert_eq!(&p[..4], &[1, 1, b'A', b'1']);
    assert_eq!(&p[4..9], &[4, 0x80, 0, 0, 200]);
    assert_eq!(read_pairs(&p).unwrap(), vec![("A".to_string(), "1".to_string()), ("LONG".to_string(), long)]);
    // the end and another request's record
    assert_eq!(end_of(&[0, 0, 0, 3, 0, 0, 0, 0]), (3, 0));
    let mut other = &[1u8, 6, 0, 2, 0, 0, 0, 0][..];
    assert!(read_record(&mut other).is_err());
    // the CGI head
    assert_eq!(cgi_head(b"Content-Type: text/html\r\n"), None, "not ended yet");
    let (st, f, used) = cgi_head(b"Status: 404 Not Found\r\nContent-Type: text/html\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\n\r\n<p>").unwrap().unwrap();
    assert_eq!((st, f.len(), used), (404, 3, 84));
    assert_eq!(cgi_head(b"Location: https://erp/x\n\nbody").unwrap().unwrap().0, 302);
    assert_eq!(cgi_head(b"Location: /local\r\n\r\n").unwrap().unwrap().0, 200, "a local Location with no Status is the script's own");
    assert_eq!(cgi_head(b"X-Powered-By: PHP/8.5\r\nContent-Type: text/plain\r\n\r\nhi").unwrap().unwrap().0, 200);
    assert!(cgi_head(b"no colon here\r\n\r\n").unwrap().is_err());
    assert!(cgi_head(b"Status: 99999\r\n\r\n").unwrap().is_err());
    assert!(dropped_field("X-Powered-By") && dropped_field("Transfer-Encoding") && !dropped_field("Set-Cookie"));
}

/// Stage ว3: what a path of a PHP site is (a script with PATH_INFO, a file, a folder's index,
/// the front controller), and what PHP is told (httpoxy, fields with `_`, forwarded fields).
#[test]
fn php_paths_and_params() {
    use crate::fastcgi::*;
    let dir = std::env::temp_dir().join(format!("phai-web-php-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("css")).unwrap();
    std::fs::create_dir_all(dir.join("shop")).unwrap();
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("index.php"), "<?php").unwrap();
    std::fs::write(dir.join("info.php"), "<?php").unwrap();
    std::fs::write(dir.join("css/a.css"), "a{}").unwrap();
    std::fs::write(dir.join("shop/index.php"), "<?php").unwrap();
    std::fs::write(dir.join("docs/index.html"), "<p>").unwrap();
    std::fs::write(dir.join(".env.php"), "<?php").unwrap();
    let real = dir.canonicalize().unwrap();
    let script = |name: &str, info: &str, file: &str| Php::Script { file: real.join(file), name: name.into(), info: info.into() };
    assert_eq!(php_target(&dir, "/info.php"), script("/info.php", "", "info.php"));
    assert_eq!(php_target(&dir, "/info.php/a/b"), script("/info.php", "/a/b", "info.php"));
    assert_eq!(php_target(&dir, "/css/a.css"), Php::File(real.join("css").join("a.css")));
    assert_eq!(php_target(&dir, "/shop/"), script("/shop/index.php", "", "shop/index.php"));
    assert_eq!(php_target(&dir, "/shop"), Php::Slash);
    assert_eq!(php_target(&dir, "/docs/"), Php::File(real.join("docs").join("index.html")), "a folder's index.html before index.php");
    assert_eq!(php_target(&dir, "/invoices/42"), script("/index.php", "", "index.php"), "the front controller");
    assert_eq!(php_target(&dir, "/"), script("/index.php", "", "index.php"));
    assert_eq!(php_target(&dir, "/nope.php"), script("/index.php", "", "index.php"), "a missing script: the front controller");
    assert_eq!(php_target(&dir, "/.env.php"), script("/index.php", "", "index.php"), "a hidden file is never run");
    std::fs::remove_file(dir.join("index.php")).unwrap();
    assert_eq!(php_target(&dir, "/invoices/42"), Php::NotFound);
    // what PHP is told
    let h = vec![
        ("host".to_string(), "erp".to_string()),
        ("content-type".to_string(), "application/x-www-form-urlencoded".to_string()),
        ("content-length".to_string(), "3".to_string()),
        ("proxy".to_string(), "http://evil:8080".to_string()),
        ("x_real_ip".to_string(), "6.6.6.6".to_string()),
        ("x-forwarded-for".to_string(), "6.6.6.6".to_string()),
        ("cookie".to_string(), "a=1".to_string()),
        ("cookie".to_string(), "b=2".to_string()),
        ("accept-language".to_string(), "th".to_string()),
    ];
    let file = real.join("info.php");
    let c = Call { method: "POST", target: "/info.php/x?y=1", query: "y=1", minor: 1, headers: &h, file: &file, name: "/info.php", info: "/x", root: "/srv/web/erp", server: "erp", peer: "192.168.50.100", peer_port: 50000, https: true, length: Some(3) };
    let p = params(&c);
    let get = |k: &str| p.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("SCRIPT_NAME"), Some("/info.php"));
    assert_eq!(get("PATH_INFO"), Some("/x"));
    assert_eq!(get("REQUEST_URI"), Some("/info.php/x?y=1"));
    assert_eq!(get("CONTENT_TYPE"), Some("application/x-www-form-urlencoded"));
    assert_eq!(get("CONTENT_LENGTH"), Some("3"));
    assert_eq!(get("HTTPS"), Some("on"));
    assert_eq!(get("SERVER_PORT"), Some("443"));
    assert_eq!(get("REMOTE_ADDR"), Some("192.168.50.100"));
    assert_eq!(get("HTTP_PROXY"), None, "httpoxy");
    assert_eq!(get("HTTP_X_REAL_IP"), None, "a name with _ is dropped");
    assert_eq!(get("HTTP_X_FORWARDED_FOR"), None);
    assert_eq!(get("HTTP_CONTENT_LENGTH"), None);
    assert_eq!(get("HTTP_COOKIE"), Some("a=1; b=2"));
    assert_eq!(get("HTTP_ACCEPT_LANGUAGE"), Some("th"));
    assert_eq!(get("REDIRECT_STATUS"), Some("200"));
    let _ = std::fs::remove_dir_all(&dir);
}
