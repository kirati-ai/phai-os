//! The server against what it must bear (docs/blueprint.md 6): run for real on a port, asked over
//! TCP with phai-http's own asking side.

use std::time::{Duration, Instant};

use phs::{Answer, Config, Reply, Request, Result, Route, Seg, Site};

static ROUTES: &[Route] = &[
    Route { segs: &[], file: "pages/index.phs", open: false },
    Route { segs: &[Seg::Lit("big")], file: "pages/big.phs", open: false },
    Route { segs: &[Seg::Lit("panic")], file: "pages/panic.phs", open: false },
    Route { segs: &[Seg::Lit("slow")], file: "pages/slow.phs", open: false },
    Route { segs: &[Seg::Lit("missing")], file: "pages/missing.phs", open: false },
    Route { segs: &[Seg::Lit("p"), Seg::Param("id")], file: "pages/p/[id].phs", open: false },
    Route { segs: &[Seg::Lit("buy")], file: "pages/buy.phs", open: false },
    Route { segs: &[Seg::Lit("panic-late")], file: "pages/panic-late.phs", open: false },
    Route { segs: &[Seg::Lit("login")], file: "pages/login.phs", open: false },
    Route { segs: &[Seg::Lit("me")], file: "pages/me.phs", open: false },
    Route { segs: &[Seg::Lit("logout")], file: "pages/logout.phs", open: false },
    Route { segs: &[Seg::Lit("hook")], file: "pages/api/hook.rs", open: true },
    Route { segs: &[Seg::Lit("hold")], file: "pages/hold.phs", open: false },
    Route { segs: &[Seg::Lit("upload")], file: "pages/upload.phs", open: false },
    Route { segs: &[Seg::Lit("guess")], file: "pages/guess.phs", open: false },
    Route { segs: &[Seg::Lit("stuck")], file: "pages/stuck.phs", open: false },
    Route { segs: &[Seg::Lit("gate")], file: "pages/gate.phs", open: false },
    Route { segs: &[Seg::Lit("grow")], file: "pages/grow.phs", open: false },
    Route { segs: &[Seg::Lit("hog")], file: "pages/hog.phs", open: false },
];

/// `/gate` waits while this is set (its own: the turned-away test's).
static GATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `/stuck` waits while this is set (its own, so no other test's `/hold` is held).
static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `/hold` waits while this is set: a page as busy as a test needs, without guessing a time.
static HOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

phs::form! {
    struct Buy { qty: u32 }
}

fn call(i: usize, req: &mut Request, _db: &(), ans: &mut Answer) -> Result<()> {
    match i {
        0 => ans.page(200, |out| {
            out.text("<p>")?;
            out.value("ไผ่ & <b>")?;
            out.text("</p>")
        }),
        1 => ans.page(200, |out| {
            for n in 0..10_000 {
                out.text("<tr><td>")?;
                out.value(&n)?;
                out.text("</td></tr>\n")?;
            }
            Ok(())
        }),
        2 => panic!("a page that fails"),
        3 => {
            std::thread::sleep(Duration::from_millis(req.query("ms").and_then(|m| m.parse().ok()).unwrap_or(3000)));
            ans.page(200, |out| out.text("slow"))
        }
        4 => Err(phs::not_found()),
        5 => {
            let id = req.param("id").to_string();
            ans.page(200, |out| out.value(&id))
        }
        6 => match req.method() {
            "POST" => match <Buy as phs::FromForm>::from_form(req) {
                Ok(b) => ans.reply(Reply::redirect(&format!("/p/{}", b.qty))),
                Err(e) => {
                    req.set_form_errors(e);
                    let msg = req.form_error("qty").unwrap_or("").to_string();
                    ans.page(422, |out| out.value(&msg))
                }
            },
            _ => ans.reply(Reply::status(405)),
        },
        7 => ans.page(200, |out| {
            for _ in 0..5000 {
                out.text("0123456789")?;
            }
            panic!("after the head went out")
        }),
        8 => match req.method() {
            "POST" => {
                req.set_session("user", req.form("name").unwrap_or(""));
                req.renew_session();
                ans.reply(Reply::redirect("/me"))
            }
            _ => ans.page(200, |out| out.text(&format!("<form method=post>{}</form>", req.csrf_field()))),
        },
        9 => {
            let who = req.session("user").unwrap_or_else(|| "-".into());
            ans.page(200, |out| out.value(&who))
        }
        10 => {
            req.end_session();
            ans.reply(Reply::redirect("/me"))
        }
        11 => ans.reply(Reply::text("hook ok")),
        13 => {
            let note = req.form("note").unwrap_or("").to_string();
            let mut ups = req.uploads();
            let mut out_text = format!("{note}|{}", ups.len());
            for u in ups.iter_mut() {
                out_text.push_str(&format!("|{}:{}:{}", u.field, u.filename, u.size));
                if u.field == "keep" {
                    let to = std::env::temp_dir().join(format!("phs-kept-{}", std::process::id())).join(&u.filename);
                    u.save_to(&to).unwrap();
                }
            }
            drop(ups);
            ans.page(200, |out| out.value(&out_text))
        }
        12 => {
            while HOLD.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            ans.page(200, |out| out.text("held"))
        }
        14 => {
            // a login page as a site writes one: the wait first, then the password (always wrong here)
            let name = req.query("name").unwrap_or("").to_string();
            if req.login_wait(&name).is_some() {
                return ans.reply(Reply::status(429));
            }
            req.login_failed(&name);
            ans.reply(Reply::status(401))
        }
        15 => {
            while STUCK.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            ans.page(200, |out| out.text("unstuck"))
        }
        16 => {
            while GATE.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            ans.page(200, |out| out.text("open"))
        }
        17 => {
            // keeps what it makes (1 MiB at a time) and writes as it goes: stopped at a write
            let mut kept: Vec<Vec<u8>> = Vec::new();
            ans.page(200, |out| {
                for n in 0..200 {
                    kept.push(vec![n as u8; 1 << 20]);
                    out.text(".")?;
                }
                out.text("not stopped")
            })
        }
        18 => {
            // grows one string and never writes: frozen by the allocator, answered by the watch
            let mut s = String::new();
            while s.len() < 200 << 20 {
                s.push_str(&"x".repeat(4096));
            }
            ans.page(200, |out| out.value(&s.len()))
        }
        _ => Err(phs::not_found()),
    }
}

fn site() -> Site<()> {
    Site { name: "test", routes: ROUTES, call, open_db: || Ok(()), sign: phs::sign::Seal::CODE }
}

fn start(cfg: Config) -> (phs::Server, String) {
    let cfg = Config { listen: "127.0.0.1:0".into(), root: std::env::temp_dir(), ..cfg };
    let s = phs::serve(site(), cfg).unwrap();
    let addr = s.addr.to_string();
    (s, addr)
}

#[test]
fn pages_small_and_large() {
    let (s, a) = start(Config::default());
    let r = phai_http::get(&a, "/").unwrap();
    assert_eq!(r.status, 200);
    assert!(r.header("content-length").is_some());
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(String::from_utf8(r.body).unwrap(), "<p>ไผ่ &amp; &lt;b&gt;</p>");

    let r = phai_http::get(&a, "/big").unwrap();
    assert_eq!(r.header("transfer-encoding"), Some("chunked"));
    let body = String::from_utf8(r.body).unwrap();
    assert_eq!(body.lines().count(), 10_000);
    assert!(body.ends_with("<tr><td>9999</td></tr>\n"));

    let r = phai_http::send(&a, "HEAD", "/big", &[], &[]).unwrap();
    assert_eq!((r.status, r.body.len()), (200, 0));
    s.stop();
}

#[test]
fn urls() {
    let (s, a) = start(Config::default());
    let r = phai_http::get(&a, "/p/%E0%B9%84%E0%B8%9C%E0%B9%88").unwrap();
    assert_eq!(String::from_utf8(r.body).unwrap(), "ไผ่");
    assert_eq!(phai_http::get(&a, "/p/%3Cb%3E").map(|r| r.body).unwrap(), b"&lt;b&gt;");
    for (path, status) in [("/missing", 404), ("/nothing/here", 404), ("/../etc/passwd", 400), ("/%2e%2e/x", 400), ("/a%00", 400), ("/a%5cb", 400)] {
        assert_eq!(phai_http::get(&a, path).unwrap().status, status, "{path}");
    }
    let r = phai_http::get(&a, "/p/1/?x=1").unwrap();
    assert_eq!((r.status, r.header("location")), (308, Some("/p/1?x=1")));
    s.stop();
}

#[test]
fn a_page_that_panics_answers_500_and_the_rest_go_on() {
    let (s, a) = start(Config { threads: 2, ..Config::default() });
    for _ in 0..5 {
        let r = phai_http::get(&a, "/panic").unwrap();
        assert_eq!(r.status, 500);
        assert!(!String::from_utf8_lossy(&r.body).contains("a page that fails"), "the reason stays in the log, not on the page");
    }
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    // after the head went out, the answer is cut short: the asker sees an error, not a page
    assert!(phai_http::get(&a, "/panic-late").is_err());
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    s.stop();
}

#[test]
fn dev_shows_the_reason() {
    let (s, a) = start(Config { dev: true, ..Config::default() });
    let r = phai_http::get(&a, "/panic").unwrap();
    assert!(String::from_utf8_lossy(&r.body).contains("a page that fails"));
    let r = phai_http::get(&a, "/").unwrap();
    assert!(String::from_utf8_lossy(&r.body).ends_with("<script src=\"/__phs/dev.js\"></script>\n"));
    assert_eq!(phai_http::get(&a, "/__phs/id").unwrap().status, 200);
    s.stop();
    let (s, a) = start(Config::default());
    assert_eq!(phai_http::get(&a, "/__phs/id").unwrap().status, 404);
    s.stop();
}

#[test]
fn a_page_that_never_ends_is_cut_and_replaced() {
    let (s, a) = start(Config { threads: 1, page_limit: Duration::from_secs(1), ..Config::default() });
    let t = Instant::now();
    let r = phai_http::get(&a, "/slow?ms=4000").unwrap();
    assert_eq!(r.status, 503);
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    // the one thread was stuck; a new one answers
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert_eq!(s.replaced.load(std::sync::atomic::Ordering::SeqCst), 1);
    s.stop();
}

#[test]
fn a_full_queue_answers_503_at_once() {
    let (s, a) = start(Config { threads: 1, queue: 1, page_limit: Duration::from_secs(30), ..Config::default() });
    let a1 = a.clone();
    let a2 = a.clone();
    HOLD.store(true, std::sync::atomic::Ordering::SeqCst);
    let busy = std::thread::spawn(move || phai_http::get(&a1, "/hold").map(|r| r.status));
    let until = |what: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !what() {
            assert!(t.elapsed() < Duration::from_secs(20), "the server never got there");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until(&|| s.busy.load(std::sync::atomic::Ordering::SeqCst) == 1);
    let queued = std::thread::spawn(move || phai_http::get(&a2, "/hold").map(|r| r.status));
    until(&|| s.waiting.load(std::sync::atomic::Ordering::SeqCst) == 1);
    let t = Instant::now();
    let r = phai_http::get(&a, "/").unwrap();
    assert_eq!(r.status, 503);
    // the two pages are held until HOLD goes (30 s at most): it did not wait for them, however slow the machine
    assert!(t.elapsed() < Duration::from_secs(10));
    HOLD.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(busy.join().unwrap().unwrap(), 200);
    assert_eq!(queued.join().unwrap().unwrap(), 200);
    s.stop();
}

/// A flood turned away: every one reads its 503 with Retry-After, though none reads before all
/// have asked and each sent part of a body the server never reads (a socket closed with that
/// unread resets, and a reset throws the answer away). 300 is past the 256 the closer once held
/// (it took them one at a time, waiting on each, and dropped the rest unanswered: load test of
/// 2026-12-15).
#[test]
fn a_flood_turned_away_reads_its_503() {
    use std::io::Write;
    use std::sync::atomic::Ordering::SeqCst;
    let (s, a) = start(Config { threads: 1, queue: 1, page_limit: Duration::from_secs(30), ..Config::default() });
    GATE.store(true, SeqCst);
    let (a1, a2) = (a.clone(), a.clone());
    let busy = std::thread::spawn(move || phai_http::get(&a1, "/gate").map(|r| r.status));
    let until = |what: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !what() {
            assert!(t.elapsed() < Duration::from_secs(5), "the server never got there");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    until(&|| s.busy.load(SeqCst) == 1);
    let queued = std::thread::spawn(move || phai_http::get(&a2, "/gate").map(|r| r.status));
    until(&|| s.waiting.load(SeqCst) == 1);
    let t = Instant::now();
    let body = vec![b'x'; 2000];
    let conns: Vec<std::net::TcpStream> = (0..300)
        .map(|_| {
            let c = std::net::TcpStream::connect(&a).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let head = format!("POST / HTTP/1.1\r\nHost: t\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n", 100_000);
            (&c).write_all(head.as_bytes()).unwrap();
            let _ = (&c).write_all(&body);
            c
        })
        .collect();
    for (i, c) in conns.iter().enumerate() {
        let r = phai_http::read_response(&mut std::io::BufReader::new(c), false).unwrap_or_else(|e| panic!("connection {i}: {e}"));
        assert_eq!(r.status, 503, "connection {i}");
        assert!(r.header("retry-after").is_some(), "connection {i}: no Retry-After");
    }
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    GATE.store(false, SeqCst);
    assert_eq!(busy.join().unwrap().unwrap(), 200);
    assert_eq!(queued.join().unwrap().unwrap(), 200);
    s.stop();
}

#[test]
fn forms_come_back_with_their_errors() {
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let ck = format!("phs_csrf={t}");
    let form = [("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", ck.as_str())];
    let r = phai_http::send(&a, "POST", "/buy", &form, format!("qty=%E0%B9%95&_csrf={t}").as_bytes()).unwrap();
    assert_eq!((r.status, r.header("location")), (303, Some("/p/5")));
    let r = phai_http::send(&a, "POST", "/buy", &form, format!("_csrf={t}&qty=abc").as_bytes()).unwrap();
    assert_eq!(r.status, 422);
    assert_eq!(String::from_utf8(r.body).unwrap(), "ต้องเป็นจำนวนเต็มไม่ติดลบ");
    s.stop();
}

#[test]
fn many_requests_one_after_another_keep_nothing() {
    let (s, a) = start(Config { threads: 4, ..Config::default() });
    let t = Instant::now();
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let a = a.clone();
            std::thread::spawn(move || {
                for _ in 0..250 {
                    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    // a request is counted after its answer went out: wait for the last few to be counted
    let w = Instant::now();
    while s.served.load(std::sync::atomic::Ordering::SeqCst) < 2000 && w.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let n = s.served.load(std::sync::atomic::Ordering::SeqCst);
    assert!(n >= 2000, "{n}");
    eprintln!("2000 requests from 8 askers in {:?} ({:.0}/s)", t.elapsed(), 2000.0 / t.elapsed().as_secs_f64());
    s.stop();
}

/// FastCGI as nginx speaks it (`fastcgi_keep_conn on`): several requests on one connection,
/// a form, a page past 64 KiB in many records, a 404, a failing page, and a body over the limit.
#[test]
fn fastcgi_behind_a_web_server() {
    use phs::fastcgi::{read_response, request_bytes};
    use std::io::{BufReader, Write};
    let (server, addr) = start(Config { fastcgi: true, ..Config::default() });
    let conn = std::net::TcpStream::connect(&addr).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut r = BufReader::new(conn.try_clone().unwrap());
    let mut w = conn;
    let params = |method: &'static str, uri: &'static str| -> Vec<(&'static str, &'static str)> {
        vec![("REQUEST_METHOD", method), ("REQUEST_URI", uri), ("SERVER_PROTOCOL", "HTTP/1.1"), ("HTTP_HOST", "shop.example")]
    };

    w.write_all(&request_bytes(1, true, &params("GET", "/"), b"")).unwrap();
    let (status, fields, body) = read_response(&mut r, 1).unwrap();
    assert_eq!(status, 200);
    assert!(fields.iter().any(|(n, v)| n == "Content-Type" && v.starts_with("text/html")));
    assert!(fields.iter().any(|(n, v)| n == "Server-Timing" && timing_ok(v)), "{fields:?}");
    // PHS's speed page, one origin, may read it (never `*`)
    assert!(fields.iter().any(|(n, v)| n == "Timing-Allow-Origin" && v == "https://phai-phs.monrak.net"), "{fields:?}");
    assert_eq!(String::from_utf8(body).unwrap(), "<p>ไผ่ &amp; &lt;b&gt;</p>");

    w.write_all(&request_bytes(2, true, &params("GET", "/big"), b"")).unwrap();
    let (status, _, body) = read_response(&mut r, 2).unwrap();
    assert_eq!(status, 200);
    assert!(body.len() > 200_000 && body.ends_with(b"<tr><td>9999</td></tr>\n"));

    let t = phs::secure::token();
    let cookie: &'static str = Box::leak(format!("phs_csrf={t}").into_boxed_str());
    let body = format!("qty=7&_csrf={t}");
    let mut p = params("POST", "/buy");
    p.push(("CONTENT_TYPE", "application/x-www-form-urlencoded"));
    p.push(("HTTP_COOKIE", cookie));
    w.write_all(&request_bytes(3, true, &p, body.as_bytes())).unwrap();
    let (status, fields, _) = read_response(&mut r, 3).unwrap();
    assert_eq!(status, 303);
    assert!(fields.iter().any(|(n, v)| n == "Location" && v == "/p/7"));

    w.write_all(&request_bytes(4, true, &params("GET", "/missing"), b"")).unwrap();
    assert_eq!(read_response(&mut r, 4).unwrap().0, 404);
    w.write_all(&request_bytes(5, true, &params("GET", "/panic"), b"")).unwrap();
    assert_eq!(read_response(&mut r, 5).unwrap().0, 500);
    // HEAD: the head, no body
    w.write_all(&request_bytes(6, true, &params("HEAD", "/"), b"")).unwrap();
    let (status, _, body) = read_response(&mut r, 6).unwrap();
    assert_eq!((status, body.len()), (200, 0));

    // a body past the limit: 413, then the connection ends
    let big = vec![b'a'; phai_http::Limits::default().body + 1];
    let mut p = params("POST", "/buy");
    p.push(("CONTENT_TYPE", "application/x-www-form-urlencoded"));
    let _ = w.write_all(&request_bytes(7, true, &p, &big));
    assert_eq!(read_response(&mut r, 7).unwrap().0, 413);

    // without keep_conn the server ends the connection after the answer
    let conn = std::net::TcpStream::connect(&addr).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    (&conn).write_all(&request_bytes(1, false, &params("GET", "/p/ไผ่"), b"")).unwrap();
    let mut r = BufReader::new(&conn);
    let (status, _, body) = read_response(&mut r, 1).unwrap();
    assert_eq!((status, body.as_slice()), (200, "ไผ่".as_bytes()));
    let mut rest = Vec::new();
    assert_eq!(std::io::Read::read_to_end(&mut r, &mut rest).unwrap(), 0);
    server.stop();
}

/// CSRF as a browser meets it: the token comes with the form's page, a post without it or
/// from another site is refused, a route open to others takes posts without it.
#[test]
fn csrf_and_sessions() {
    let (s, a) = start(Config::default());
    let page = phai_http::get(&a, "/login").unwrap();
    assert_eq!(page.status, 200);
    let set = page.header("set-cookie").unwrap().to_string();
    assert!(set.starts_with("phs_csrf=") && set.contains("HttpOnly") && set.contains("SameSite=Lax"), "{set}");
    let token = set["phs_csrf=".len()..set.find(';').unwrap()].to_string();
    let html = String::from_utf8(page.body).unwrap();
    assert!(html.contains(&format!("name=\"_csrf\" value=\"{token}\"")), "{html}");

    let ck = format!("phs_csrf={token}");
    let form = |extra: &[(&'static str, &'static str)], ck: &str| -> Vec<(String, String)> {
        let mut h = vec![("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()), ("Cookie".to_string(), ck.to_string())];
        h.extend(extra.iter().map(|(a, b)| (a.to_string(), b.to_string())));
        h
    };
    let send = |path: &str, headers: &[(String, String)], body: &str| {
        let h: Vec<(&str, &str)> = headers.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        phai_http::send(&a, "POST", path, &h, body.as_bytes()).unwrap()
    };
    // refused: no token, a wrong token, another site, another origin; the page did not run
    for (headers, body) in [
        (form(&[], &ck), "name=x".to_string()),
        (form(&[], &ck), format!("name=x&_csrf={}", phs::secure::token())),
        (form(&[], "phs_csrf=nope"), "name=x&_csrf=nope".to_string()),
        (form(&[("Sec-Fetch-Site", "cross-site")], &ck), format!("name=x&_csrf={token}")),
        (form(&[("Origin", "https://evil.example")], &ck), format!("name=x&_csrf={token}")),
    ] {
        let r = send("/login", &headers, &body);
        assert_eq!(r.status, 403, "{headers:?} {body}");
        assert!(String::from_utf8(r.body).unwrap().contains("403"));
    }
    // a route open to others
    assert_eq!(send("/hook", &form(&[], ""), "x=1").status, 200);

    // log in: a session starts, its id is new after login, the page sees who
    let r = send("/login", &form(&[("Origin", "http://phs.test")], &ck), &format!("name=%E0%B8%A3%E0%B8%B8%E0%B9%88%E0%B8%87&_csrf={token}"));
    assert_eq!(r.status, 403, "Origin is checked against Host");
    let host = format!("http://{a}");
    let origin: &'static str = Box::leak(host.into_boxed_str());
    let r = send("/login", &form(&[("Origin", origin)], &ck), &format!("name=%E0%B8%A3%E0%B8%B8%E0%B9%88%E0%B8%87&_csrf={token}"));
    assert_eq!(r.status, 303);
    let sess: Vec<&str> = r.headers.iter().filter(|(n, v)| n.eq_ignore_ascii_case("set-cookie") && v.starts_with("phs_session=")).map(|(_, v)| v.as_str()).collect();
    assert_eq!(sess.len(), 1, "one session cookie, the renewed one: {:?}", r.headers);
    assert!(sess[0].contains("HttpOnly"));
    let sid = &sess[0]["phs_session=".len()..sess[0].find(';').unwrap()];
    let both = format!("{ck}; phs_session={sid}");
    let me = phai_http::send(&a, "GET", "/me", &[("Cookie", both.as_str())], b"").unwrap();
    assert_eq!(String::from_utf8(me.body).unwrap(), "รุ่ง");
    // someone else's guess, or no session: nobody
    let me = phai_http::send(&a, "GET", "/me", &[("Cookie", &format!("phs_session={}", phs::secure::token()))], b"").unwrap();
    assert_eq!(String::from_utf8(me.body).unwrap(), "-");
    // log out: the session is gone on the server, not only in the browser
    let r = send("/logout", &form(&[], &both), &format!("_csrf={token}"));
    assert_eq!(r.status, 303);
    assert!(r.headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("set-cookie") && v.starts_with("phs_session=;") && v.contains("Max-Age=0")));
    let me = phai_http::send(&a, "GET", "/me", &[("Cookie", both.as_str())], b"").unwrap();
    assert_eq!(String::from_utf8(me.body).unwrap(), "-");
    s.stop();
}

/// Files with a form: text fields reach the form (the CSRF field among them), files reach the
/// page, what the page does not keep is gone after the request.
#[test]
fn uploads_reach_the_page_and_do_not_pile_up() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let ck = format!("phs_csrf={t}");
    let mut body = Vec::new();
    let mut part = |head: &str, data: &[u8]| {
        body.extend_from_slice(format!("--B0und\r\n{head}\r\n\r\n").as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    };
    part("Content-Disposition: form-data; name=\"_csrf\"", t.as_bytes());
    part("Content-Disposition: form-data; name=\"note\"", "ไผ่".as_bytes());
    part("Content-Disposition: form-data; name=\"pic\"; filename=\"../รูป.png\"\r\nContent-Type: image/png", &[0u8; 5000]);
    part("Content-Disposition: form-data; name=\"keep\"; filename=\"เก็บ.txt\"", b"kept");
    body.extend_from_slice(b"--B0und--\r\n");
    let folder = phs::upload::folder();
    let before = std::fs::read_dir(&folder).map(|r| r.count()).unwrap_or(0);
    let h = [("Content-Type", "multipart/form-data; boundary=B0und"), ("Cookie", ck.as_str())];
    let r = phai_http::send(&a, "POST", "/upload", &h, &body).unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(String::from_utf8(r.body).unwrap(), "ไผ่|2|pic:รูป.png:5000|keep:เก็บ.txt:4");
    let kept = std::env::temp_dir().join(format!("phs-kept-{}", std::process::id())).join("เก็บ.txt");
    assert_eq!(std::fs::read(&kept).unwrap(), b"kept");
    // the one not kept is gone (the answer went out before the request was dropped: wait a moment)
    let t0 = Instant::now();
    while std::fs::read_dir(&folder).map(|r| r.count()).unwrap_or(0) > before && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_dir(&folder).map(|r| r.count()).unwrap_or(0), before);
    // refused, and not one file written: no cookie; another site; a token that is wrong
    let count = || std::fs::read_dir(&folder).map(|r| r.count()).unwrap_or(0);
    let wrong = format!("phs_csrf={}", phs::secure::token());
    let tries: [Vec<(&str, &str)>; 3] = [
        vec![("Content-Type", "multipart/form-data; boundary=B0und")],
        vec![("Content-Type", "multipart/form-data; boundary=B0und"), ("Cookie", ck.as_str()), ("Sec-Fetch-Site", "cross-site")],
        vec![("Content-Type", "multipart/form-data; boundary=B0und"), ("Cookie", wrong.as_str())],
    ];
    for h in &tries {
        assert_eq!(phai_http::send(&a, "POST", "/upload", h, &body).unwrap().status, 403);
        assert_eq!(count(), before, "a refused form wrote a file");
    }
    let _ = std::fs::remove_dir_all(kept.parent().unwrap());
    s.stop();
}

/// Pages carry a CSP whose nonce is the request's own, the device left closed, and HSTS only
/// when the request came over HTTPS.
#[test]
fn pages_carry_a_strict_policy() {
    let (s, a) = start(Config::default());
    let r = phai_http::send(&a, "GET", "/", &[], b"").unwrap();
    let csp = r.header("content-security-policy").expect("a CSP").to_string();
    assert!(csp.contains("script-src 'self' 'nonce-") && csp.contains("object-src 'none'"), "{csp}");
    assert!(r.header("permissions-policy").is_some_and(|p| p.contains("camera=()")));
    assert!(r.header("strict-transport-security").is_none(), "no HSTS over plain HTTP");
    // a nonce for each answer
    let r2 = phai_http::send(&a, "GET", "/", &[], b"").unwrap();
    assert_ne!(r2.header("content-security-policy").unwrap(), csp);
    let r3 = phai_http::send(&a, "GET", "/", &[("X-Forwarded-Proto", "https")], b"").unwrap();
    assert!(r3.header("strict-transport-security").is_some());
    s.stop();
}

/// A site whose data folder is inside public/ does not start: its sessions would be files anyone
/// could ask for.
#[test]
fn data_inside_public_does_not_start() {
    let root = std::env::temp_dir().join(format!("phs-pubdata-{}", std::process::id()));
    std::fs::create_dir_all(root.join("public")).unwrap();
    for inside in [root.join("public").join(".sessions"), root.join("public").join("a").join("..").join("b")] {
        let cfg = Config { listen: "127.0.0.1:0".into(), root: root.clone(), session_dir: Some(inside.clone()), ..Config::default() };
        let e = phs::serve(site(), cfg).err().unwrap_or_else(|| panic!("{} started", inside.display()));
        assert!(e.to_string().contains("public/"), "{e}");
    }
    // beside public/ is fine
    let cfg = Config { listen: "127.0.0.1:0".into(), root: root.clone(), session_dir: Some(root.join("data").join(".sessions")), ..Config::default() };
    phs::serve(site(), cfg).unwrap().stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// Over HTTPS the cookies are `__Host-` ones (Secure, Path=/, no Domain), and a plain-named
/// cookie there, which a neighbour could have planted, opens nothing.
#[test]
fn host_cookies_over_https() {
    let (s, a) = start(Config::default());
    let https = [("X-Forwarded-Proto", "https")];
    let page = phai_http::send(&a, "GET", "/login", &https, b"").unwrap();
    let set = page.header("set-cookie").unwrap().to_string();
    assert!(set.starts_with("__Host-phs_csrf=") && set.contains("; Secure") && set.contains("Path=/") && !set.contains("Domain"), "{set}");
    let token = set["__Host-phs_csrf=".len()..set.find(';').unwrap()].to_string();
    let post = |cookie: String| {
        let h = [("X-Forwarded-Proto", "https"), ("Content-Type", "application/x-www-form-urlencoded"), ("Cookie", cookie.as_str())];
        phai_http::send(&a, "POST", "/login", &h, format!("name=x&_csrf={token}").as_bytes()).unwrap().status
    };
    assert_eq!(post(format!("phs_csrf={token}")), 403, "a plain name over HTTPS is not read");
    assert_eq!(post(format!("__Host-phs_csrf={token}")), 303);
    // over plain HTTP the names stay as they were
    let plain = phai_http::get(&a, "/login").unwrap();
    assert!(plain.header("set-cookie").unwrap().starts_with("phs_csrf="));
    s.stop();
}

/// "It came over HTTPS" is believed only from a proxy that was set: with none trusted, the
/// header a visitor sends changes nothing.
#[test]
fn forwarded_proto_only_from_a_trusted_proxy() {
    let (s, a) = start(Config { trust_proxy: Vec::new(), ..Config::default() });
    let r = phai_http::send(&a, "GET", "/login", &[("X-Forwarded-Proto", "https")], b"").unwrap();
    assert!(r.header("strict-transport-security").is_none());
    assert!(r.header("set-cookie").unwrap().starts_with("phs_csrf="), "not a __Host- cookie");
    s.stop();
    assert_eq!(phs::server::parse_trust("none").unwrap(), Vec::<std::net::IpAddr>::new());
    assert_eq!(phs::server::parse_trust("10.0.0.1, ::1").unwrap().len(), 2);
    assert!(phs::server::parse_trust("nginx").is_err());
}

/// The known attacks, as a visitor sends them: raw bytes on a real connection.
#[test]
fn known_attacks() {
    use std::io::{Read, Write};
    let root = std::env::temp_dir().join(format!("phs-attacks-{}", std::process::id()));
    std::fs::create_dir_all(root.join("public/css")).unwrap();
    std::fs::write(root.join("public/css/site.css"), "p{}").unwrap();
    std::fs::write(root.join("public/.env"), "SECRET").unwrap();
    std::fs::write(root.join("secret.txt"), "no-secret-here").unwrap();
    let cfg = Config { listen: "127.0.0.1:0".into(), root: root.clone(), ..Config::default() };
    let s = phs::serve(site(), cfg).unwrap();
    let a = s.addr.to_string();
    let raw = |bytes: &[u8]| -> String {
        let mut c = std::net::TcpStream::connect(&a).unwrap();
        c.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        c.write_all(bytes).unwrap();
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    };
    // request smuggling: a length and chunks together, two lengths, a chunked body with a
    // second request hidden in it: refused, and never two answers from one
    for req in [
        "POST /hook HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\nGET /secret HTTP/1.1\r\nHost: a\r\n\r\n",
        "POST /hook HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nContent-Length: 40\r\n\r\nx=1&",
        "POST /hook HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked, identity\r\n\r\n0\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\n Folded: header\r\n\r\n",
    ] {
        let got = raw(req.as_bytes());
        assert!(got.starts_with("HTTP/1.1 4") || got.starts_with("HTTP/1.1 501") || got.is_empty() || req.starts_with("POST /hook HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nTransfer"), "{req:?}\n{got}");
        assert!(got.matches("HTTP/1.1 ").count() <= 1, "two answers from one request: {req:?}\n{got}");
        assert!(!got.contains("no-secret-here"));
    }
    // a bare LF ends a line (RFC 9112 2.2 allows it): read as one, never as two requests
    let got = raw(b"GET / HTTP/1.1\r\nHost: a\nX: bare LF\r\nConnection: close\r\n\r\n");
    assert_eq!(got.matches("HTTP/1.1 ").count(), 1, "{got}");
    // a header name with a line break or a CR in a value is no new header
    let got = raw(b"GET / HTTP/1.1\r\nHost: a\r\nX-A: 1\rSet-Cookie: x=1\r\n\r\n");
    assert!(!got.to_ascii_lowercase().contains("set-cookie: x=1"), "{got}");
    // every way out of public/ the old tricks know
    for p in [
        "/../secret.txt", "/%2e%2e/secret.txt", "/%2E%2E%2Fsecret.txt", "/css/..%2f..%2fsecret.txt", "/%c0%ae%c0%ae/secret.txt",
        "/..%5csecret.txt", "/css%5c..%5c..%5csecret.txt", "/.env", "/%2eenv", "/css/site.css%00.txt", "/css/site.css::$DATA",
        "/CSS/../../secret.txt", "/css/./../../secret.txt", "/%252e%252e/secret.txt", "/\u{ff0e}\u{ff0e}/secret.txt",
    ] {
        let got = raw(format!("GET {p} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").as_bytes());
        assert!(!got.contains("no-secret-here") && !got.contains("SECRET"), "{p}\n{got}");
        assert!(!got.starts_with("HTTP/1.1 200"), "{p}\n{got}");
    }
    let name = "a".repeat(100_000);
    let got = raw(format!("GET /{name} HTTP/1.1\r\nHost: a\r\n\r\n").as_bytes());
    assert!(got.is_empty() || got.starts_with("HTTP/1.1 4"), "a 100 KB path: {}", &got[..got.len().min(80)]);
    // the plain file is still served
    assert!(raw(b"GET /css/site.css HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").contains("p{}"));
    s.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// Slowloris: every thread held by a visitor who sends a byte now and then. Past the head's
/// deadline they are let go, and others are answered again.
#[test]
fn slow_heads_do_not_hold_the_threads() {
    use std::io::Write;
    let (s, a) = start(Config { threads: 2, queue: 64, head_timeout: Duration::from_millis(800), read_timeout: Duration::from_secs(5), ..Config::default() });
    let slow: Vec<_> = (0..2)
        .map(|_| {
            let a = a.clone();
            std::thread::spawn(move || {
                let mut c = std::net::TcpStream::connect(&a).unwrap();
                let t = Instant::now();
                for b in b"GET / HTTP/1.1\r\nHost: a\r\nX-Slow: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" {
                    if c.write_all(&[*b]).is_err() || t.elapsed() > Duration::from_secs(5) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                t.elapsed()
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    let r = phai_http::get(&a, "/").unwrap();
    assert_eq!(r.status, 200);
    assert!(t.elapsed() < Duration::from_secs(3), "others waited {:?} behind the slow ones", t.elapsed());
    for h in slow {
        let held = h.join().unwrap();
        assert!(held < Duration::from_secs(3), "a slow head held its connection {held:?}");
    }
    s.stop();
}

/// One address may not take a site for itself: past its connections at once, 503; past its
/// requests a second, 429. Each refusal is a line in the log (here: stderr).
#[test]
fn one_address_cannot_take_the_site() {
    use std::io::Write;
    // loopback is a trusted proxy by default (not counted): here it is a visitor like any other
    let (s, a) = start(Config { trust_proxy: Vec::new(), max_per_ip: 2, rate_per_ip: 1000.0, burst_per_ip: 1000.0, threads: 4, ..Config::default() });
    let mut held: Vec<std::net::TcpStream> = (0..2).map(|_| std::net::TcpStream::connect(&a).unwrap()).collect();
    for c in &mut held {
        c.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 503, "a third connection at once");
    drop(held);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200, "the places come back");
    s.stop();

    let (s, a) = start(Config { trust_proxy: Vec::new(), rate_per_ip: 0.001, burst_per_ip: 3.0, ..Config::default() });
    let got: Vec<u16> = (0..6).map(|_| phai_http::get(&a, "/").unwrap().status).collect();
    assert_eq!(got.iter().filter(|c| **c == 200).count(), 3, "{got:?}");
    assert!(got[3..].iter().all(|c| *c == 429), "{got:?}");
    s.stop();
}

/// Asks on one connection, reading each answer off the same reader (keep-alive).
struct Kept {
    w: std::net::TcpStream,
    r: std::io::BufReader<std::net::TcpStream>,
}

impl Kept {
    fn open(a: &str) -> Kept {
        let w = std::net::TcpStream::connect(a).unwrap();
        w.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Kept { r: std::io::BufReader::new(w.try_clone().unwrap()), w }
    }
    fn send(&mut self, raw: &str) {
        use std::io::Write;
        self.w.write_all(raw.as_bytes()).unwrap();
    }
    fn answer(&mut self) -> phai_http::Response {
        phai_http::read_response(&mut self.r, false).unwrap()
    }
    /// The server closed its side: nothing more comes.
    fn closed(&mut self) -> bool {
        use std::io::Read;
        let mut b = [0u8; 1];
        matches!(self.r.read(&mut b), Ok(0) | Err(_))
    }
}

const GET: &str = "GET / HTTP/1.1\r\nHost: t\r\n\r\n";

/// The lobby full (it holds `queue` connections): a kept connection with nothing more asked is
/// closed gently, never sent a 503 it did not ask for (a client reads that as the answer to its
/// next request).
#[test]
fn a_full_lobby_closes_a_quiet_kept_connection_without_a_503() {
    use std::io::Read;
    let (s, a) = start(Config { threads: 1, queue: 1, keep_alive: Duration::from_secs(30), ..Config::default() });
    let mut first = Kept::open(&a);
    first.send(GET);
    assert_eq!(first.answer().status, 200);
    // the first waits in the lobby; the second, answered, finds it full
    std::thread::sleep(Duration::from_millis(200));
    let mut second = Kept::open(&a);
    second.send(GET);
    assert_eq!(second.answer().status, 200);
    let mut rest = Vec::new();
    let _ = second.r.read_to_end(&mut rest);
    assert!(rest.is_empty(), "nothing unasked: {:?}", String::from_utf8_lossy(&rest));
    // the first is still kept and asks again
    first.send(GET);
    assert_eq!(first.answer().status, 200);
    s.stop();
}

#[test]
fn keep_alive_answers_many_on_one_connection() {
    let (s, a) = start(Config::default());
    let mut c = Kept::open(&a);
    for n in 0..3 {
        c.send(GET);
        let r = c.answer();
        assert_eq!(r.status, 200, "request {n}");
        assert!(r.header("connection").is_none(), "kept: {:?}", r.headers);
        assert!(String::from_utf8_lossy(&r.body).contains("ไผ่ &amp;"));
    }
    // two at once (pipelined) come back in order
    c.send(&format!("GET /p/1 HTTP/1.1\r\nHost: t\r\n\r\nGET /p/2 HTTP/1.1\r\nHost: t\r\n\r\n"));
    assert_eq!(c.answer().body, b"1");
    assert_eq!(c.answer().body, b"2");
    // a request with a body leaves the connection where the next one starts
    c.send("POST /buy HTTP/1.1\r\nHost: t\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 5\r\n\r\nqty=2");
    let _ = c.answer();
    c.send(GET);
    assert_eq!(c.answer().status, 200, "after a body");
    // a large page, in chunks, then another
    c.send("GET /big HTTP/1.1\r\nHost: t\r\n\r\n");
    assert!(c.answer().body.len() > 100_000);
    c.send(GET);
    assert_eq!(c.answer().status, 200);
    // the asker says close: answered so, and closed
    c.send("GET / HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
    assert_eq!(c.answer().header("connection"), Some("close"));
    assert!(c.closed());
    // HTTP/1.0: closed after its answer
    let mut c = Kept::open(&a);
    c.send("GET / HTTP/1.0\r\n\r\n");
    assert_eq!(c.answer().header("connection"), Some("close"));
    assert!(c.closed());
    s.stop();
}

#[test]
fn keep_alive_has_ends() {
    // at most this many requests on one connection
    let (s, a) = start(Config { keep_alive_requests: 3, ..Config::default() });
    let mut c = Kept::open(&a);
    for n in 1..=3 {
        c.send(GET);
        let r = c.answer();
        assert_eq!(r.header("connection"), if n == 3 { Some("close") } else { None }, "request {n}");
    }
    assert!(c.closed());
    s.stop();
    // a quiet connection ends after keep_alive
    let (s, a) = start(Config { keep_alive: Duration::from_secs(1), ..Config::default() });
    let mut c = Kept::open(&a);
    c.send(GET);
    assert_eq!(c.answer().status, 200);
    let t = Instant::now();
    assert!(c.closed());
    assert!(t.elapsed() >= Duration::from_millis(800) && t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    s.stop();
    // 0: never kept
    let (s, a) = start(Config { keep_alive: Duration::ZERO, ..Config::default() });
    let mut c = Kept::open(&a);
    c.send(GET);
    assert_eq!(c.answer().header("connection"), Some("close"));
    s.stop();
}

#[test]
fn a_kept_connection_never_keeps_others_out() {
    // one thread: a visitor that keeps its connection and says nothing more
    let (s, a) = start(Config { threads: 1, keep_alive: Duration::from_secs(30), ..Config::default() });
    let mut quiet = Kept::open(&a);
    quiet.send(GET);
    assert!(quiet.answer().header("connection").is_none(), "kept");
    // another comes: answered at once, and the quiet one is still kept: it waits in the lobby,
    // not on the thread (Fable's review F-02), and asks again when it likes
    let t = Instant::now();
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    quiet.send(GET);
    assert_eq!(quiet.answer().status, 200, "the quiet one asks again");
    s.stop();
}

/// Fable's review F-02 (2026-12-13), at the settings a site really runs with (only loopback not
/// trusted, so it is a visitor): one address's quiet connections, or its slow bodies, held every
/// thread, and everyone else waited 40 s.
#[test]
fn one_address_cannot_hold_the_threads() {
    use std::io::{Read, Write};
    let (s, a) = start(Config { trust_proxy: Vec::new(), threads: 4, ..Config::default() });
    // 30 connections that say nothing (the door lets 32 in from one address)
    let quiet: Vec<std::net::TcpStream> = (0..30).map(|_| std::net::TcpStream::connect(&a).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert!(t.elapsed() < Duration::from_secs(2), "behind 30 quiet connections: {:?}", t.elapsed());
    drop(quiet);
    std::thread::sleep(Duration::from_millis(300));
    // 6 bodies coming a byte at a time: 2 are read (a quarter of 4 threads, at least 2), the rest 503
    let slow: Vec<_> = (0..6)
        .map(|_| {
            let a = a.clone();
            std::thread::spawn(move || {
                let mut c = std::net::TcpStream::connect(&a).unwrap();
                c.write_all(b"POST /form HTTP/1.1\r\nHost: a\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 100000\r\n\r\n").unwrap();
                let _ = c.set_read_timeout(Some(Duration::from_millis(50)));
                let t = Instant::now();
                let mut got = Vec::new();
                while t.elapsed() < Duration::from_secs(4) {
                    if c.write_all(b"a").is_err() {
                        break;
                    }
                    let mut b = [0u8; 512];
                    match c.read(&mut b) {
                        Ok(0) => break,
                        Ok(n) => got.extend_from_slice(&b[..n]),
                        Err(_) => {}
                    }
                    if !got.is_empty() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                String::from_utf8_lossy(&got).starts_with("HTTP/1.1 503")
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    let t = Instant::now();
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert!(t.elapsed() < Duration::from_secs(2), "behind slow bodies: {:?}", t.elapsed());
    let refused = slow.into_iter().map(|h| h.join().unwrap()).filter(|r| *r).count();
    assert_eq!(refused, 4, "a quarter of the threads, at least 2, read bodies from one address");
    s.stop();
}

/// A head that comes a piece at a time waits in the lobby and is answered when whole, the pieces
/// in any size; pipelined requests come back in order.
#[test]
fn heads_in_pieces_and_requests_in_a_row() {
    use std::io::{Read, Write};
    let (s, a) = start(Config { threads: 1, ..Config::default() });
    let mut c = std::net::TcpStream::connect(&a).unwrap();
    for piece in [&b"\r\nGE"[..], b"T / HTTP/1.1\r", b"\nHost: a\r\n", b"\r\n"] {
        c.write_all(piece).unwrap();
        std::thread::sleep(Duration::from_millis(250));
    }
    let mut r = std::io::BufReader::new(c.try_clone().unwrap());
    let first = phai_http::read_response(&mut r, false).unwrap();
    assert_eq!(first.status, 200);
    c.write_all(b"GET / HTTP/1.1\r\nHost: a\r\n\r\nGET /nothing-here HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    assert_eq!(phai_http::read_response(&mut r, false).unwrap().status, 200);
    assert_eq!(phai_http::read_response(&mut r, false).unwrap().status, 404);
    let mut rest = Vec::new();
    let _ = r.read_to_end(&mut rest);
    s.stop();
}

#[test]
fn a_kept_connection_does_not_go_around_the_rate() {
    let (s, a) = start(Config { trust_proxy: Vec::new(), rate_per_ip: 0.001, burst_per_ip: 3.0, ..Config::default() });
    let mut c = Kept::open(&a);
    let mut got = Vec::new();
    for _ in 0..6 {
        c.send(GET);
        let r = c.answer();
        got.push(r.status);
        if r.status == 429 {
            break;
        }
    }
    assert_eq!(got, [200, 200, 200, 429], "the same tokens as new connections");
    assert!(c.closed());
    s.stop();
}

/// Behind a proxy (loopback, trusted by default) each visitor is its own by `X-Forwarded-For`:
/// its own rate, its own wait after wrong passwords. The audit of 2026-12-12 (v3 HIGH-01): every
/// visitor was the proxy, 127.0.0.1, so one guesser made everyone wait up to 15 minutes, and
/// none was held to a rate.
#[test]
fn behind_a_proxy_each_visitor_is_its_own() {
    let (s, a) = start(Config { rate_per_ip: 0.001, burst_per_ip: 3.0, ..Config::default() });
    let from = |ip: &str, path: &str| phai_http::send(&a, "GET", path, &[("X-Forwarded-For", ip)], b"").unwrap().status;
    let got: Vec<u16> = (0..5).map(|_| from("203.0.113.10", "/")).collect();
    assert_eq!(got, [200, 200, 200, 429, 429], "one visitor past its rate");
    assert_eq!(from("198.51.100.20", "/"), 200, "another is not held");
    // a visitor's own field before the proxy's: the proxy's (the last) counts
    let both = phai_http::send(&a, "GET", "/", &[("X-Forwarded-For", "198.51.100.77"), ("X-Forwarded-For", "203.0.113.10")], b"").unwrap();
    assert_eq!(both.status, 429, "a field of its own does not make it someone else");
    s.stop();

    let (s, a) = start(Config::default());
    let from = |ip: &str, path: &str| phai_http::send(&a, "GET", path, &[("X-Forwarded-For", ip)], b"").unwrap().status;
    for i in 0..8 {
        from("203.0.113.10", &format!("/guess?name=n{i}"));
    }
    assert_eq!(from("203.0.113.10", "/guess?name=other"), 429, "the guesser waits");
    assert_eq!(from("198.51.100.20", "/guess?name=owner"), 401, "the owner from elsewhere does not");
    // a proxy that gives no address: no one is known, so no one waits for anyone else
    for i in 0..8 {
        assert_ne!(phai_http::get(&a, &format!("/guess?name=m{i}")).unwrap().status, 500);
    }
    assert_eq!(phai_http::get(&a, "/guess?name=fresh").unwrap().status, 401);
    s.stop();

    // no proxy trusted: the field is the visitor's own words, not believed (one address, one wait)
    let (s, a) = start(Config { trust_proxy: Vec::new(), ..Config::default() });
    let from = |ip: &str, path: &str| phai_http::send(&a, "GET", path, &[("X-Forwarded-For", ip)], b"").unwrap().status;
    for i in 0..8 {
        from(&format!("203.0.113.{i}"), &format!("/guess?name=k{i}"));
    }
    assert_eq!(from("198.51.100.20", "/guess?name=owner"), 429, "a spoofed field changes nothing");
    s.stop();
}

/// FastCGI: each visitor (REMOTE_ADDR) is held to its rate as over HTTP (v3 HIGH-01: no limit at all).
#[test]
fn fastcgi_holds_each_visitor_to_its_rate() {
    use phs::fastcgi::{read_response, request_bytes};
    use std::io::{BufReader, Write};
    let (server, addr) = start(Config { fastcgi: true, rate_per_ip: 0.001, burst_per_ip: 2.0, ..Config::default() });
    let conn = std::net::TcpStream::connect(&addr).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut r = BufReader::new(conn.try_clone().unwrap());
    let mut w = conn;
    let mut ask = |id: u16, remote: &'static str| {
        let p = vec![("REQUEST_METHOD", "GET"), ("REQUEST_URI", "/"), ("SERVER_PROTOCOL", "HTTP/1.1"), ("HTTP_HOST", "shop.example"), ("REMOTE_ADDR", remote)];
        w.write_all(&request_bytes(id, true, &p, b"")).unwrap();
        read_response(&mut r, id).unwrap().0
    };
    assert_eq!([ask(1, "203.0.113.10"), ask(2, "203.0.113.10"), ask(3, "203.0.113.10")], [200, 200, 429]);
    assert_eq!(ask(4, "198.51.100.20"), 200, "another visitor, on the same connection");
    // the web server's own address (no visitor known): not counted
    assert!((5..10).all(|id| ask(id, "127.0.0.1") == 200));
    server.stop();
}

/// A page that panics may leave its database inside a transaction: its thread opens a new
/// connection for the next request (the audit of 2026-12-12).
#[test]
fn a_page_that_panics_lets_its_database_go() {
    static OPENS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn call_db(i: usize, req: &mut Request, _db: &usize, ans: &mut Answer) -> Result<()> {
        call(i, req, &(), ans)
    }
    let site = Site { name: "db", routes: ROUTES, call: call_db, open_db: || Ok(OPENS.fetch_add(1, std::sync::atomic::Ordering::SeqCst)), sign: phs::sign::Seal::CODE };
    let s = phs::serve(site, Config { listen: "127.0.0.1:0".into(), root: std::env::temp_dir(), threads: 1, ..Config::default() }).unwrap();
    let a = s.addr.to_string();
    let opens = || OPENS.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert_eq!(opens(), 1, "one connection for the thread");
    assert_eq!(phai_http::get(&a, "/panic").unwrap().status, 500);
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    assert_eq!(opens(), 2, "a new one after the panic");
    // on a kept connection too: the connection goes on, the database is a new one
    let mut k = Kept::open(&a);
    k.send("GET /panic HTTP/1.1\r\nHost: t\r\n\r\n");
    assert_eq!(k.answer().status, 500);
    k.send(GET);
    assert_eq!(k.answer().status, 200);
    assert_eq!(opens(), 3);
    s.stop();
}

/// Pages that never end: past `threads * 2` (at least 4) stuck at once no more threads are
/// started for them, and when they end the site has its threads back (the audit of 2026-12-12:
/// a thread was started for every one, without end).
#[test]
fn stuck_pages_do_not_start_threads_without_end() {
    use std::io::{Read, Write};
    STUCK.store(true, std::sync::atomic::Ordering::SeqCst);
    let (s, a) = start(Config { threads: 2, page_limit: Duration::from_secs(1), ..Config::default() });
    let askers: Vec<_> = (0..6)
        .map(|_| {
            let a = a.clone();
            std::thread::spawn(move || phai_http::get(&a, "/stuck").map(|r| r.status).unwrap_or(0))
        })
        .collect();
    let t = Instant::now();
    while s.replaced.load(std::sync::atomic::Ordering::SeqCst) < 6 && t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.replaced.load(std::sync::atomic::Ordering::SeqCst), 6);
    for h in askers {
        assert_eq!(h.join().unwrap(), 503);
    }
    // 2 threads + 4 stuck at most: the 2 owed are not started, so nothing answers now
    let c = std::net::TcpStream::connect(&a).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
    (&c).write_all(b"GET / HTTP/1.1\r\nHost: t\r\n\r\n").unwrap();
    let mut b = [0u8; 16];
    assert!((&c).read(&mut b).is_err(), "no thread was free");
    // the stuck ones end: the owed threads start and answer what waited
    STUCK.store(false, std::sync::atomic::Ordering::SeqCst);
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let r = phai_http::read_response(&mut std::io::BufReader::new(&c), false).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    s.stop();
}

/// The tests that count the files in the uploads folder (one process, one folder) take turns.
static FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn files_waiting() -> usize {
    std::fs::read_dir(phs::upload::folder()).map(|r| r.count()).unwrap_or(0)
}

/// Waits (at most 10 s) until `ok`.
fn soon(ok: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while !ok() {
        if t.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// A multipart body with the boundary `B0und`.
fn multipart(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = Vec::new();
    for (head, data) in parts {
        b.extend_from_slice(format!("--B0und\r\n{head}\r\n\r\n").as_bytes());
        b.extend_from_slice(data);
        b.extend_from_slice(b"\r\n");
    }
    b.extend_from_slice(b"--B0und--\r\n");
    b
}

const TOKEN_FIELD: &str = "Content-Disposition: form-data; name=\"_csrf\"";

fn file_part(name: &str) -> String {
    format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{name}.bin\"")
}

/// The head of a multipart POST to /upload with the visitor's cookie (and `extra` fields).
fn upload_head(t: &str, framing: &str, extra: &str) -> String {
    format!("POST /upload HTTP/1.1\r\nHost: t\r\nCookie: phs_csrf={t}\r\nContent-Type: multipart/form-data; boundary=B0und\r\n{framing}{extra}\r\n")
}

/// `body` as chunks of `size` bytes.
fn chunked(body: &[u8], size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for c in body.chunks(size) {
        out.extend_from_slice(format!("{:x}\r\n", c.len()).as_bytes());
        out.extend_from_slice(c);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"0\r\n\r\n");
    out
}

/// Sends `head` and `body` on a new connection from another thread (the server may answer and
/// close before the body is all sent) and reads the answer.
fn send_raw(a: &str, head: String, body: Vec<u8>) -> std::io::Result<phai_http::Response> {
    use std::io::Write;
    let c = std::net::TcpStream::connect(a)?;
    c.set_read_timeout(Some(Duration::from_secs(20)))?;
    let w = c.try_clone()?;
    let sender = std::thread::spawn(move || {
        let mut w = w;
        let _ = w.write_all(head.as_bytes()).and_then(|_| w.write_all(&body));
    });
    let r = phai_http::read_response(&mut std::io::BufReader::new(&c), false).map_err(|e| std::io::Error::other(e.to_string()));
    drop(c);
    let _ = sender.join();
    r
}

/// A 20 MiB file with --max-body at 1 MiB: read off the connection as it comes, straight to disk
/// (a body read whole would be refused past 1 MiB), with Content-Length and chunked; the
/// connection goes on after each.
#[test]
fn a_large_upload_is_streamed_and_the_connection_goes_on() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    assert_eq!(Config::default().limits.body, 1 << 20);
    let t = phs::secure::token();
    let data: Vec<u8> = (0..20u32 << 20).map(|i| (i % 253) as u8).collect();
    let body = multipart(&[(TOKEN_FIELD, t.as_bytes()), ("Content-Disposition: form-data; name=\"note\"", b"big"), (&file_part("f"), &data)]);
    let before = files_waiting();
    let mut c = Kept::open(&a);
    c.send(&upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), ""));
    {
        use std::io::Write;
        c.w.write_all(&body).unwrap();
    }
    let r = c.answer();
    assert_eq!((r.status, String::from_utf8_lossy(&r.body).into_owned()), (200, format!("big|1|f:f.bin:{}", data.len())));
    assert!(r.header("connection").is_none(), "kept after an upload: {:?}", r.headers);
    c.send(GET);
    assert_eq!(c.answer().status, 200, "the next request on the same connection");
    // chunked, in pieces of every kind of size
    c.send(&upload_head(&t, "Transfer-Encoding: chunked\r\n", ""));
    {
        use std::io::Write;
        c.w.write_all(&chunked(&body, 70_001)).unwrap();
    }
    let r = c.answer();
    assert_eq!((r.status, String::from_utf8_lossy(&r.body).into_owned()), (200, format!("big|1|f:f.bin:{}", data.len())));
    c.send(GET);
    assert_eq!(c.answer().status, 200);
    assert!(soon(|| files_waiting() == before), "the files not kept are gone");
    s.stop();
}

/// A file part reaches the disk while it comes; the sender stops halfway and closes: its file goes.
#[test]
fn a_sender_that_stops_mid_file_leaves_nothing() {
    use std::io::Write;
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let body = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![7u8; 10 << 20])]);
    let before = files_waiting();
    let mut c = std::net::TcpStream::connect(&a).unwrap();
    c.write_all(upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), "").as_bytes()).unwrap();
    c.write_all(&body[..2 << 20]).unwrap();
    assert!(soon(|| files_waiting() > before), "the file is on disk before its body is all here");
    drop(c);
    assert!(soon(|| files_waiting() == before), "a file cut short is deleted");
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200, "the thread goes on");
    s.stop();
}

/// Past a limit: 413, no file remains; the text fields have --max-body's limit; 0: no uploads.
#[test]
fn uploads_past_their_limits() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config { max_upload: 1 << 20, ..Config::default() });
    let t = phs::secure::token();
    let before = files_waiting();
    let big = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![1u8; 2 << 20])]);
    // said in Content-Length: refused before a byte is read
    let r = send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", big.len()), ""), Vec::new()).unwrap();
    assert_eq!((r.status, r.header("connection")), (413, Some("close")));
    // chunked: found while it comes, the half-written file deleted
    let r = send_raw(&a, upload_head(&t, "Transfer-Encoding: chunked\r\n", ""), chunked(&big, 16_384)).unwrap();
    assert_eq!(r.status, 413);
    assert!(soon(|| files_waiting() == before), "no file remains");
    // a text field over --max-body (1 MiB): it would be held in memory
    let field = multipart(&[(TOKEN_FIELD, t.as_bytes()), ("Content-Disposition: form-data; name=\"note\"", &vec![b'a'; (1 << 20) + 10])]);
    let r = send_raw(&a, upload_head(&t, "Transfer-Encoding: chunked\r\n", ""), chunked(&field, 65_536)).unwrap();
    assert_eq!(r.status, 413);
    // within the limit: taken
    let small = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![1u8; 1000])]);
    let r = send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", small.len()), ""), small.clone()).unwrap();
    assert_eq!(String::from_utf8_lossy(&r.body), "|1|f:f.bin:1000");
    s.stop();
    let (s, a) = start(Config { max_upload: 0, ..Config::default() });
    let r = send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", small.len()), ""), small).unwrap();
    assert_eq!(r.status, 413, "0: no uploads");
    assert!(soon(|| files_waiting() == before));
    s.stop();
}

/// The token may come after the file (which waits in a temporary file); a wrong token, or none,
/// keeps no file: 403 and nothing left. `X-CSRF-Token` as for any post.
#[test]
fn a_forged_upload_keeps_no_file() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let before = files_waiting();
    let file = file_part("f");
    let data = vec![3u8; 300_000];
    let send = |parts: &[(&str, &[u8])], extra: &str| {
        let b = multipart(parts);
        send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", b.len()), extra), b).unwrap()
    };
    let r = send(&[(&file, &data), (TOKEN_FIELD, t.as_bytes())], "");
    assert_eq!((r.status, String::from_utf8_lossy(&r.body).into_owned()), (200, "|1|f:f.bin:300000".to_string()), "the token after the file");
    let wrong = phs::secure::token();
    for (parts, extra) in [
        (vec![(file.as_str(), data.as_slice()), (TOKEN_FIELD, wrong.as_bytes())], ""),
        (vec![(TOKEN_FIELD, wrong.as_bytes()), (file.as_str(), data.as_slice())], ""),
        (vec![(file.as_str(), data.as_slice())], ""),
        (vec![(TOKEN_FIELD, t.as_bytes()), (file.as_str(), data.as_slice())], "X-CSRF-Token: 0000\r\n"),
    ] {
        let r = send(&parts, extra);
        assert_eq!(r.status, 403, "{extra}");
        // the temporary file goes once the answer is out: waited for, as the test above does (it
        // failed once in the whole suite with a build running beside it, 2026-12-17)
        assert!(soon(|| files_waiting() == before), "a forged form left a file");
    }
    let r = send(&[(&file, &data)], &format!("X-CSRF-Token: {t}\r\n"));
    assert_eq!(String::from_utf8_lossy(&r.body), "|1|f:f.bin:300000", "the token in the header");
    // another site: refused on the head, before its body is read
    let r = send(&[(TOKEN_FIELD, t.as_bytes()), (&file, &data)], "Sec-Fetch-Site: cross-site\r\n");
    assert_eq!(r.status, 403);
    // no page takes it: its files are read off, never written
    let b = multipart(&[(&file, &data)]);
    let r = send_raw(&a, format!("POST /nothing HTTP/1.1\r\nHost: t\r\nContent-Type: multipart/form-data; boundary=B0und\r\nContent-Length: {}\r\n\r\n", b.len()), b).unwrap();
    assert_eq!(r.status, 404);
    assert!(soon(|| files_waiting() == before));
    s.stop();
}

/// What looks like the boundary inside a file is the file's: the bytes come back as they were.
#[test]
fn a_boundary_look_alike_inside_a_file_is_data() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let mut data = b"--B0und\r\n--B0un\r\n\r\n--B0unx\r\n-B0und--\r\n\r\n-B0und-\r--B0und\n--B0und".to_vec();
    data.extend(std::iter::repeat_n(b"\r\n--B0un".as_slice(), 20_000).flatten());
    let b = multipart(&[(TOKEN_FIELD, t.as_bytes()), ("Content-Disposition: form-data; name=\"keep\"; filename=\"look.bin\"", &data)]);
    let r = send_raw(&a, upload_head(&t, "Transfer-Encoding: chunked\r\n", ""), chunked(&b, 4093)).unwrap();
    assert_eq!(String::from_utf8_lossy(&r.body), format!("|1|keep:look.bin:{}", data.len()));
    let kept = std::env::temp_dir().join(format!("phs-kept-{}", std::process::id())).join("look.bin");
    assert_eq!(std::fs::read(&kept).unwrap(), data);
    let _ = std::fs::remove_file(kept);
    s.stop();
}

/// FastCGI: a multipart body in STDIN records is read as it comes too (3 MiB past --max-body's
/// 1 MiB), and the connection goes on.
#[test]
fn fastcgi_streams_uploads() {
    use phs::fastcgi::{read_response, request_bytes};
    use std::io::{BufReader, Write};
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, addr) = start(Config { fastcgi: true, ..Config::default() });
    let conn = std::net::TcpStream::connect(&addr).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut r = BufReader::new(conn.try_clone().unwrap());
    let mut w = conn;
    let t = phs::secure::token();
    let cookie = format!("phs_csrf={t}");
    let body = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![9u8; 3 << 20])]);
    let len = body.len().to_string();
    let p = [
        ("REQUEST_METHOD", "POST"),
        ("REQUEST_URI", "/upload"),
        ("SERVER_PROTOCOL", "HTTP/1.1"),
        ("HTTP_HOST", "t"),
        ("HTTP_COOKIE", cookie.as_str()),
        ("CONTENT_TYPE", "multipart/form-data; boundary=B0und"),
        ("CONTENT_LENGTH", len.as_str()),
    ];
    let before = files_waiting();
    w.write_all(&request_bytes(1, true, &p, &body)).unwrap();
    let (status, _, got) = read_response(&mut r, 1).unwrap();
    assert_eq!((status, String::from_utf8_lossy(&got).into_owned()), (200, format!("|1|f:f.bin:{}", 3 << 20)));
    w.write_all(&request_bytes(2, true, &[("REQUEST_METHOD", "GET"), ("REQUEST_URI", "/"), ("HTTP_HOST", "t")], b"")).unwrap();
    assert_eq!(read_response(&mut r, 2).unwrap().0, 200, "the connection goes on");
    assert!(soon(|| files_waiting() == before));
    s.stop();
}

/// Reading an upload is not the page's time: one that takes longer than `page_limit` but keeps
/// `min_body_rate` is taken; one slower than the rate is ended, and its file goes.
#[test]
fn an_upload_is_held_to_its_pace_not_to_the_page_limit() {
    use std::io::{Read, Write};
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = || Config { page_limit: Duration::from_secs(1), body_grace: Duration::from_secs(1), min_body_rate: 64 * 1024, ..Config::default() };
    let (s, a) = start(cfg());
    let t = phs::secure::token();
    let before = files_waiting();
    let body = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![5u8; 600_000])]);
    // about 200 KB/s for 3 s: past the page's 1 s, within the pace
    let mut c = Kept::open(&a);
    c.send(&upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), ""));
    let t0 = Instant::now();
    for piece in body.chunks(40_000) {
        c.w.write_all(piece).unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    let r = c.answer();
    assert!(t0.elapsed() > Duration::from_secs(2), "{:?}", t0.elapsed());
    assert_eq!((r.status, String::from_utf8_lossy(&r.body).into_owned()), (200, "|1|f:f.bin:600000".to_string()));
    assert_eq!(s.replaced.load(std::sync::atomic::Ordering::SeqCst), 0, "the watch left it alone");
    c.send(GET);
    assert_eq!(c.answer().status, 200, "and the connection goes on");
    // 10 bytes a second: ended once past the grace and the rate, its file deleted
    let mut c = std::net::TcpStream::connect(&a).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    c.write_all(upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), "").as_bytes()).unwrap();
    c.write_all(&body[..2000]).unwrap();
    let t0 = Instant::now();
    let mut ended = false;
    let mut b = [0u8; 256];
    while !ended && t0.elapsed() < Duration::from_secs(8) {
        if c.write_all(&body[2000..2001]).is_err() {
            ended = true;
        }
        match c.read(&mut b) {
            Ok(0) => ended = true,
            Err(e) if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => ended = true,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ended && t0.elapsed() < Duration::from_secs(4), "a sender below the rate is ended: {:?}", t0.elapsed());
    assert!(soon(|| files_waiting() == before), "its file is gone");
    s.stop();
}

/// The uploads folder unusable (a file where it should be): 500 and the connection closed, nothing
/// left; once it is usable again, uploads work.
#[test]
fn an_upload_that_cannot_be_stored_answers_500() {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let t = phs::secure::token();
    let folder = phs::upload::folder();
    assert!(soon(|| files_waiting() == 0), "the other tests left nothing");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::write(&folder, b"not a folder").unwrap();
    let body = multipart(&[(TOKEN_FIELD, t.as_bytes()), (&file_part("f"), &vec![1u8; 200_000])]);
    let r = send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), ""), body.clone());
    std::fs::remove_file(&folder).unwrap();
    let r = r.unwrap();
    assert_eq!((r.status, r.header("connection")), (500, Some("close")), "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(files_waiting(), 0);
    let r = send_raw(&a, upload_head(&t, &format!("Content-Length: {}\r\n", body.len()), ""), body).unwrap();
    assert_eq!(String::from_utf8_lossy(&r.body), "|1|f:f.bin:200000");
    s.stop();
}

/// Fable's review F-05: FastCGI says who the visitor is (REMOTE_ADDR, HTTPS), so only the web
/// servers named in trust_proxy may speak it; none named, the site does not start.
#[test]
fn fastcgi_only_from_the_web_server_named() {
    use std::io::{Read, Write};
    let cfg = Config { listen: "127.0.0.1:0".into(), root: std::env::temp_dir(), fastcgi: true, trust_proxy: Vec::new(), ..Config::default() };
    assert!(phs::serve(site(), cfg).is_err(), "FastCGI with no web server named");
    let (s, addr) = start(Config { fastcgi: true, trust_proxy: vec!["10.9.9.9".parse().unwrap()], ..Config::default() });
    let mut c = std::net::TcpStream::connect(&addr).unwrap();
    let _ = c.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = c.write_all(&phs::fastcgi::request_bytes(1, false, &[("REQUEST_METHOD", "GET"), ("SCRIPT_NAME", "/"), ("REMOTE_ADDR", "1.2.3.4")], b""));
    let mut got = Vec::new();
    let _ = c.read_to_end(&mut got);
    assert!(got.is_empty(), "loopback is not the web server named: {} bytes came back", got.len());
    s.stop();
}

/// Fable's review F-12: a GET (anyone's, no cookie, no token) with a multipart body wrote its
/// files to disk; a request that changes nothing keeps no file. And files left by a process killed
/// mid-upload are swept by their age.
#[test]
fn a_get_keeps_no_upload_and_old_ones_are_swept() {
    // it writes files of its own into the folder: without the lock, a test beside it counted them
    // in its `before`, and once they were gone its count never matched again (the upload tests
    // that failed now and then under load, 2026-12-18)
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let (s, a) = start(Config::default());
    let body = multipart(&[("Content-Disposition: form-data; name=\"note\"", b"x"), (&file_part("pic"), &[7u8; 300_000])]);
    let head = format!("GET /upload HTTP/1.1\r\nHost: t\r\nContent-Type: multipart/form-data; boundary=B0und\r\nContent-Length: {}\r\n\r\n", body.len());
    let r = send_raw(&a, head, body).unwrap();
    assert_eq!(String::from_utf8_lossy(&r.body), "x|0", "the field read, no file kept");
    s.stop();
    let folder = phs::upload::folder();
    std::fs::create_dir_all(&folder).unwrap();
    let left = folder.join(format!("left-{}", std::process::id()));
    let fresh = folder.join(format!("fresh-{}", std::process::id()));
    std::fs::write(&left, b"half an upload").unwrap();
    std::fs::write(&fresh, b"being written").unwrap();
    let f = std::fs::File::options().write(true).open(&left).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(4 * 3600)).unwrap();
    drop(f);
    phs::upload::sweep_left(Duration::from_secs(3 * 3600));
    assert!(!left.exists(), "a file left by a killed process is swept");
    assert!(fresh.exists(), "one being written stays");
    let _ = std::fs::remove_file(&fresh);
}

/// Fable's review F-19: a line ended by LF alone is refused (how requests are smuggled past a
/// proxy that reads it otherwise); `Expect: 100-continue` is answered before the body.
#[test]
fn bare_lf_refused_and_continue_answered() {
    use std::io::{BufRead, Read, Write};
    let (s, a) = start(Config::default());
    let mut c = std::net::TcpStream::connect(&a).unwrap();
    c.write_all(b"GET / HTTP/1.1\nHost: a\n\n").unwrap();
    let mut r = std::io::BufReader::new(c);
    assert_eq!(phai_http::read_response(&mut r, false).unwrap().status, 400);
    let mut c = std::net::TcpStream::connect(&a).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(b"POST /form HTTP/1.1\r\nHost: a\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 3\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n").unwrap();
    let mut r = std::io::BufReader::new(c.try_clone().unwrap());
    let mut first = String::new();
    r.read_line(&mut first).unwrap();
    assert!(first.starts_with("HTTP/1.1 100"), "{first:?}");
    let mut blank = String::new();
    r.read_line(&mut blank).unwrap();
    c.write_all(b"a=1").unwrap();
    let mut rest = Vec::new();
    let _ = r.read_to_end(&mut rest);
    assert!(String::from_utf8_lossy(&rest).starts_with("HTTP/1.1 "), "a final answer follows");
    s.stop();
}

/// Files of public/ are asked again only when changed: an ETag, a 304 with no body for one the
/// browser has (on a kept connection the next answer still reads right), a year for `?v=`.
#[test]
fn files_not_sent_again_when_unchanged() {
    use std::io::{Read, Write};
    let root = std::env::temp_dir().join(format!("phs-etag-{}", std::process::id()));
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::write(root.join("public/site.css"), "body{color:red}").unwrap();
    let cfg = Config { listen: "127.0.0.1:0".into(), root: root.clone(), ..Config::default() };
    let s = phs::serve(site(), cfg).unwrap();
    let a = s.addr.to_string();
    let raw = |bytes: &[u8]| -> String {
        let mut c = std::net::TcpStream::connect(&a).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(bytes).unwrap();
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    };
    let field = |got: &str, name: &str| got.lines().find_map(|l| l.split_once(": ").filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string()));
    let first = raw(b"GET /site.css HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    assert!(first.starts_with("HTTP/1.1 200") && first.ends_with("body{color:red}"), "{first}");
    // every answer says how long it took: a file, a page, a page not found
    assert!(field(&first, "server-timing").is_some_and(|v| timing_ok(&v)), "{first}");
    for path in ["/", "/nosuch"] {
        let got = raw(format!("GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").as_bytes());
        assert!(field(&got, "server-timing").is_some_and(|v| timing_ok(&v)), "{got}");
        assert_eq!(field(&got, "timing-allow-origin").as_deref(), Some("https://phai-phs.monrak.net"), "{got}");
    }
    let tag = field(&first, "etag").expect("an ETag");
    assert_eq!(field(&first, "cache-control").as_deref(), Some("no-cache"));
    // the browser has it: 304, no body; then a second request on the same connection
    let got = raw(format!("GET /site.css HTTP/1.1\r\nHost: a\r\nIf-None-Match: W/\"x\", {tag}\r\n\r\nGET /site.css?v=abc HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").as_bytes());
    let (one, two) = got.split_at(got.find("HTTP/1.1 200").expect("the second answer"));
    assert!(one.starts_with("HTTP/1.1 304") && !one.contains("body{") && field(one, "etag").as_deref() == Some(tag.as_str()), "{one}");
    assert!(two.ends_with("body{color:red}") && field(two, "cache-control").as_deref() == Some("public, max-age=31536000, immutable"), "{two}");
    // another tag, or changed since: the file again
    assert!(raw(b"GET /site.css HTTP/1.1\r\nHost: a\r\nIf-None-Match: \"old\"\r\nConnection: close\r\n\r\n").starts_with("HTTP/1.1 200"));
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(root.join("public/site.css"), "body{color:green}").unwrap();
    let got = raw(format!("GET /site.css HTTP/1.1\r\nHost: a\r\nIf-None-Match: {tag}\r\nConnection: close\r\n\r\n").as_bytes());
    assert!(got.starts_with("HTTP/1.1 200") && got.ends_with("body{color:green}"), "{got}");
    // HEAD the same
    assert!(raw(format!("HEAD /site.css HTTP/1.1\r\nHost: a\r\nIf-None-Match: *\r\nConnection: close\r\n\r\n").as_bytes()).starts_with("HTTP/1.1 304"));
    s.stop();
    let _ = std::fs::remove_dir_all(&root);
}

/// `phs;dur=` then milliseconds with exactly three decimals (W3C Server Timing).
fn timing_ok(v: &str) -> bool {
    v.strip_prefix("phs;dur=").and_then(|d| d.split_once('.')).is_some_and(|(ms, frac)| !ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit()) && frac.len() == 3 && frac.bytes().all(|b| b.is_ascii_digit()))
}

/// `--max-memory`: a page that keeps what it makes is stopped at its next write and answered 500,
/// the same thread answers the next request, and pages within the budget are as before.
#[test]
fn a_page_past_its_memory_budget_is_stopped_at_a_write() {
    let (s, a) = start(Config { threads: 1, max_memory: 8 << 20, ..Config::default() });
    let t = Instant::now();
    let r = phai_http::get(&a, "/grow").unwrap();
    assert_eq!(r.status, 500, "{}", String::from_utf8_lossy(&r.body));
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // the one thread goes on: nothing replaced, the pages within the budget answer as before
    assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    let big = phai_http::get(&a, "/big").unwrap();
    assert_eq!(big.status, 200);
    assert!(big.body.ends_with(b"<tr><td>9999</td></tr>\n"));
    assert_eq!(phai_http::get(&a, "/grow").unwrap().status, 500, "again, the same");
    assert_eq!(s.replaced.load(std::sync::atomic::Ordering::SeqCst), 0);
    s.stop();
}

/// A page that grows without a write: the allocation past half as much again is never made, the
/// thread is frozen holding at most that, the watch answers 500 and a new thread takes its place.
#[test]
fn a_page_that_grows_without_writing_is_frozen_and_replaced() {
    let (s, a) = start(Config { threads: 2, max_memory: 8 << 20, ..Config::default() });
    let t = Instant::now();
    let r = phai_http::get(&a, "/hog").unwrap();
    assert_eq!(r.status, 500, "{}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("memory"));
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // the watch counts it just after its answer went out
    assert!(soon(|| s.replaced.load(std::sync::atomic::Ordering::SeqCst) == 1));
    for _ in 0..4 {
        assert_eq!(phai_http::get(&a, "/").unwrap().status, 200);
    }
    s.stop();
}

/// A site being replaced by its new version: who is taken already is answered, also one whose
/// request is still coming; a kept connection with nothing asked is closed.
#[test]
fn a_request_half_sent_when_the_stop_comes_is_answered() {
    use std::io::{Read, Write};
    let (s, a) = start(Config::default());
    let mut half = std::net::TcpStream::connect(&a).unwrap();
    half.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").unwrap();
    let mut kept = std::net::TcpStream::connect(&a).unwrap();
    kept.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let at = std::sync::atomic::Ordering::SeqCst;
    assert!(soon(|| s.arriving.load(at) == 2), "both in the lobby: {}", s.arriving.load(at));
    s.stop();
    assert!(soon(|| s.arriving.load(at) == 1), "the quiet one is closed");
    std::thread::sleep(Duration::from_millis(150));
    half.write_all(b"\r\n").unwrap();
    half.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut got = String::new();
    half.read_to_string(&mut got).unwrap();
    assert!(got.starts_with("HTTP/1.1 200"), "{got}");
    assert!(soon(|| s.arriving.load(at) + s.busy.load(at) + s.waiting.load(at) == 0), "nothing left to wait for");
}
