use super::*;

const CONF: &str = "# the office's sites\n[site intranet]\nname = intranet Intranet.Example.com.\nfolder = /srv/web/intranet/\n\n[site wiki]\npath = /wiki\nfolder = /srv/web/wiki\non = no\n\n[site home]\ndefault = yes\nfolder = /srv/web/home\n";

fn settings() -> Settings {
    Settings::parse(CONF).unwrap()
}

#[test]
fn the_settings_are_read() {
    let s = settings();
    assert_eq!(s.sites.len(), 3);
    assert_eq!(s.sites[0], Site { id: "intranet".into(), kind: Kind::Names(vec!["intranet".into(), "intranet.example.com".into()]), folder: "/srv/web/intranet".into(), on: true });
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
    let mut more = Site { id: "erp".into(), kind: Kind::Names(vec!["erp".into()]), folder: "/srv/web/erp".into(), on: true };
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
