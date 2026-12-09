//! A program for phai-web to pass requests on to, and the checks of what passes (stage ว2;
//! docs/web.md). A development tool: it is on no CD.
//!
//!   pass-check serve ADDR            answer on ADDR (127.0.0.1:7070) as a site's program would
//!   pass-check check WEB HOST PATH   ask phai-web at WEB (127.0.0.1:80) for the site HOST (its
//!                                    name, sent as Host) under PATH (`/` for a site by name, `/api`
//!                                    for a path site) and say what came back, each line PASS or FAIL
//!
//! What the program answers:
//!   GET  /echo          the request's line and fields, as they came to it
//!   GET  /big?mb=N      N MiB with no length (chunked), a piece at a time
//!   POST /count         how many bytes the body had (any size, chunked or not), read a piece at a time
//!   GET  /slow?s=N      after N seconds
//!   GET  /status?c=N    status N, no body
//!   Upgrade: phai-echo  101, then every byte back until the asker stops

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve", addr] => serve(addr),
        ["check", web, host, path] => std::process::exit(check(web, host, path)),
        _ => {
            eprintln!("usage: pass-check serve ADDR | check WEB HOST PATH");
            std::process::exit(2)
        }
    }
}

fn serve(addr: &str) {
    let l = TcpListener::bind(addr).unwrap_or_else(|e| panic!("{addr}: {e}"));
    eprintln!("pass-check: answering on {addr}");
    for s in l.incoming().flatten() {
        std::thread::spawn(move || {
            let _ = answer(s);
        });
    }
}

fn query(q: &str, k: &str) -> Option<u64> {
    q.split('&').find_map(|p| p.strip_prefix(&format!("{k}=")).and_then(|v| v.parse().ok()))
}

fn answer(s: TcpStream) -> std::io::Result<()> {
    let mut w = s.try_clone()?;
    let mut r = BufReader::new(s);
    let Ok(Some(req)) = phai_http::read_request_head(&mut r, &phai_http::Limits::default()) else { return Ok(()) };
    if req.header("upgrade") == Some("phai-echo") {
        w.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: phai-echo\r\nConnection: Upgrade\r\n\r\n")?;
        let early = r.buffer().to_vec();
        w.write_all(&early)?;
        let mut raw = r.into_inner();
        let mut buf = [0u8; 4096];
        loop {
            let n = raw.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            w.write_all(&buf[..n])?;
        }
    }
    let ok = |w: &mut TcpStream, body: &str| w.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nX-Mine: yes\r\nConnection: close, X-Mine\r\n\r\n{body}", body.len()).as_bytes());
    match (req.method.as_str(), req.path.as_str()) {
        (_, "/echo") => {
            let mut t = format!("{} {}\n", req.method, req.target);
            for (n, v) in &req.headers {
                t += &format!("{n}: {v}\n");
            }
            ok(&mut w, &t)
        }
        ("GET", "/big") => {
            let mb = query(&req.query, "mb").unwrap_or(1);
            w.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\n\r\n")?;
            let piece = vec![b'x'; 1 << 20];
            let mut cw = phai_http::ChunkedWriter::new(&mut w);
            for _ in 0..mb {
                cw.write_all(&piece)?;
            }
            cw.finish()
        }
        ("POST", "/count") => {
            let mut n = 0u64;
            let mut buf = vec![0u8; 64 << 10];
            match phai_http::request_framing(&req) {
                Ok(phai_http::Framing::Length(len)) => {
                    let mut t = (&mut r).take(len);
                    loop {
                        let k = t.read(&mut buf)?;
                        if k == 0 {
                            break;
                        }
                        n += k as u64;
                    }
                }
                Ok(phai_http::Framing::Chunked) => {
                    let mut c = phai_http::Chunked::new(&mut r);
                    loop {
                        let k = c.read(&mut buf)?;
                        if k == 0 {
                            break;
                        }
                        n += k as u64;
                    }
                }
                _ => {}
            }
            ok(&mut w, &n.to_string())
        }
        ("GET", "/slow") => {
            std::thread::sleep(Duration::from_secs(query(&req.query, "s").unwrap_or(70)));
            ok(&mut w, "late")
        }
        ("GET", "/status") => {
            let c = query(&req.query, "c").unwrap_or(204);
            w.write_all(format!("HTTP/1.1 {c} X\r\nContent-Length: 0\r\n\r\n").as_bytes())
        }
        _ => w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
    }
}

// ---- the checks, through phai-web ----

struct Got {
    status: u16,
    head: Vec<(String, String)>,
    body: Vec<u8>,
    raw_head: String,
}

/// One request through phai-web, the answer whole (except /big, counted).
fn ask(web: &str, req: &[u8], body: Option<(&mut dyn Read, bool)>, keep_body: bool) -> std::io::Result<(Got, u64)> {
    let mut s = TcpStream::connect(web)?;
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    s.write_all(req)?;
    if let Some((src, chunked)) = body {
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if chunked {
                s.write_all(format!("{n:x}\r\n").as_bytes())?;
                s.write_all(&buf[..n])?;
                s.write_all(b"\r\n")?;
            } else {
                s.write_all(&buf[..n])?;
            }
        }
        if chunked {
            s.write_all(b"0\r\n\r\n")?;
        }
    }
    let mut r = BufReader::new(s);
    let mut res = phai_http::read_response_head(&mut r).map_err(|e| std::io::Error::other(e.to_string()))?;
    while res.status == 100 {
        res = phai_http::read_response_head(&mut r).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    let raw_head = res.headers.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join("\n");
    let framing = phai_http::response_framing(&res, false).map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut body = Vec::new();
    let mut n = 0u64;
    let mut sink = |src: &mut dyn Read| -> std::io::Result<()> {
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let k = src.read(&mut buf)?;
            if k == 0 {
                return Ok(());
            }
            n += k as u64;
            if keep_body {
                body.extend_from_slice(&buf[..k]);
            }
        }
    };
    match framing {
        phai_http::Framing::Length(len) => sink(&mut (&mut r).take(len))?,
        phai_http::Framing::Chunked => sink(&mut phai_http::Chunked::new(&mut r))?,
        phai_http::Framing::Close => sink(&mut r)?,
        phai_http::Framing::None => {}
    }
    Ok((Got { status: res.status, head: res.headers, body, raw_head }, n))
}

fn check(web: &str, host: &str, path: &str) -> i32 {
    let p = path.trim_end_matches('/');
    let mut failed = 0;
    let mut say = |good: bool, what: String| {
        println!("{} {what}", if good { "PASS" } else { "FAIL" });
        if !good {
            failed += 1;
        }
    };
    let get = |target: &str, extra: &str| format!("GET {p}{target} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n");

    // 1. the head the program was given
    match ask(web, get("/echo?a=%2F", "X-Forwarded-For: 6.6.6.6\r\nConnection: keep-alive, X-Drop\r\nX-Drop: 1\r\nCookie: k=v\r\n").as_bytes(), None, true) {
        Ok((g, _)) => {
            let t = String::from_utf8_lossy(&g.body).to_string();
            say(g.status == 200, format!("echo: {}", g.status));
            say(t.lines().next() == Some("GET /echo?a=%2F"), format!("target as the program got it: {}", t.lines().next().unwrap_or("")));
            say(t.contains(&format!("host: {host}\n")), "Host kept".into());
            say(!t.contains("6.6.6.6") && t.contains("x-forwarded-for: "), format!("X-Forwarded-For this server's: {}", t.lines().find(|l| l.starts_with("x-forwarded-for")).unwrap_or("")));
            say(!t.contains("x-drop"), "a field named in Connection not passed".into());
            say(t.contains("cookie: k=v"), "Cookie passed".into());
            say(t.contains("via: 1.1 ") && t.contains("(Phai Web)"), format!("{}", t.lines().find(|l| l.starts_with("via")).unwrap_or("no via")));
            if p.is_empty() {
                say(!t.contains("x-forwarded-prefix"), "no X-Forwarded-Prefix for a site by name".into());
            } else {
                say(t.contains(&format!("x-forwarded-prefix: {p}\n")), format!("X-Forwarded-Prefix {p}"));
            }
            say(g.head.iter().all(|(n, _)| !n.eq_ignore_ascii_case("x-mine")), "the program's field named in its Connection not passed back".into());
        }
        Err(e) => say(false, format!("echo: {e}")),
    }
    // 2. a large answer of no length: passed a piece at a time, chunked again
    let t0 = Instant::now();
    match ask(web, get("/big?mb=300", "").as_bytes(), None, false) {
        Ok((g, n)) => {
            let chunked = g.raw_head.to_ascii_lowercase().contains("transfer-encoding: chunked");
            say(g.status == 200 && n == 300 << 20 && chunked, format!("300 MiB of no length: {n} bytes, chunked {chunked}, {:.1} s", t0.elapsed().as_secs_f64()));
        }
        Err(e) => say(false, format!("big: {e}")),
    }
    // 3. uploads past phai-web's own 1 MiB, with a length and chunked, Expect: 100-continue
    for (mb, chunked) in [(200u64, false), (50, true)] {
        let t0 = Instant::now();
        let len = mb << 20;
        let head = if chunked {
            format!("POST {p}/count HTTP/1.1\r\nHost: {host}\r\nTransfer-Encoding: chunked\r\n\r\n")
        } else {
            format!("POST {p}/count HTTP/1.1\r\nHost: {host}\r\nContent-Length: {len}\r\nExpect: 100-continue\r\n\r\n")
        };
        let mut src = std::io::repeat(b'u').take(len);
        match ask(web, head.as_bytes(), Some((&mut src, chunked)), true) {
            Ok((g, _)) => say(g.status == 200 && g.body == len.to_string().as_bytes(), format!("upload {mb} MiB{}: the program counted {}, {:.1} s", if chunked { " chunked" } else { "" }, String::from_utf8_lossy(&g.body), t0.elapsed().as_secs_f64())),
            Err(e) => say(false, format!("upload {mb} MiB: {e}")),
        }
    }
    // 4. statuses with no body
    for c in [204u16, 304, 404, 500] {
        match ask(web, get(&format!("/status?c={c}"), "").as_bytes(), None, true) {
            Ok((g, _)) => say(g.status == c, format!("status {c} passed back as {}", g.status)),
            Err(e) => say(false, format!("status {c}: {e}")),
        }
    }
    // 5. an upgrade: 101, then bytes both ways
    let up = (|| -> std::io::Result<String> {
        let mut s = TcpStream::connect(web)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.write_all(format!("GET {p}/tunnel HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: phai-echo\r\n\r\nearly-").as_bytes())?;
        let mut r = BufReader::new(s.try_clone()?);
        let res = phai_http::read_response_head(&mut r).map_err(|e| std::io::Error::other(e.to_string()))?;
        if res.status != 101 {
            return Ok(format!("status {}", res.status));
        }
        s.write_all("สวัสดี".as_bytes())?;
        let want = "early-สวัสดี".len();
        let mut got = Vec::new();
        while got.len() < want {
            let buf = r.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let n = buf.len();
            got.extend_from_slice(buf);
            r.consume(n);
        }
        Ok(String::from_utf8_lossy(&got).to_string())
    })();
    match up {
        Ok(t) => say(t == "early-สวัสดี", format!("upgrade (phai-echo): {t}")),
        Err(e) => say(false, format!("upgrade: {e}")),
    }
    // 6. a loop: a request that has been through this server
    match ask(web, get("/echo", "Via: 1.1 x, 1.1 placeholder\r\n").replace("placeholder", &format!("{} (Phai Web)", server_name())).as_bytes(), None, true) {
        Ok((g, _)) => say(g.status == 508, format!("a request that came round: {}", g.status)),
        Err(e) => say(false, format!("loop: {e}")),
    }
    println!("{} failed", failed);
    failed.min(100)
}

fn server_name() -> String {
    std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string()
}
