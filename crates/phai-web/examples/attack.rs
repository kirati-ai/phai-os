//! phai-web attacked as a reverse proxy: requests made so that it and the program behind it might
//! disagree on where one ends (request smuggling), an upgrade taken for granted, one asker given
//! another's answer. From the holes found in another proxy (Cloudflare, 2026-03: CVE-2026-2833,
//! -2835, -2836) and RFC 9110 7.8, RFC 9112 6. A development tool: it is on no CD.
//!
//!   attack WEB HOST PATH ADDR     ask phai-web at WEB (127.0.0.1:80) for the site HOST under PATH
//!                                 (`/` for a site by name) whose program is at ADDR (127.0.0.1:7070).
//!                                 This is that program: nothing else may listen there.
//!
//! The program writes down every byte that reaches it, so what phai-web let through is seen, not guessed.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A second request hidden behind the first; it must never reach the program.
const HIDDEN: &str = "GET /SMUGGLED HTTP/1.1\r\nHost: x\r\n\r\n";

struct Program {
    /// What each connection from phai-web brought.
    seen: Mutex<Vec<Vec<u8>>>,
    /// What it answers; `{n}` is the connection's number.
    says: Mutex<String>,
}

fn program(l: TcpListener, p: Arc<Program>) {
    for mut s in l.incoming().flatten() {
        let p = p.clone();
        std::thread::spawn(move || {
            let n = {
                let mut seen = p.seen.lock().unwrap();
                seen.push(Vec::new());
                seen.len() - 1
            };
            let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
            let mut buf = [0u8; 8192];
            let mut answered = false;
            loop {
                match s.read(&mut buf) {
                    Ok(0) => return,
                    Ok(k) => p.seen.lock().unwrap()[n].extend_from_slice(&buf[..k]),
                    // quiet: what was to come has come; answer once, then hear what follows
                    Err(_) if !answered => {
                        answered = true;
                        let says = p.says.lock().unwrap().replace("{n}", &n.to_string());
                        if s.write_all(says.as_bytes()).is_err() {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        });
    }
}

/// Sends `req` in one write; everything that comes back until phai-web closes.
fn ask(web: &str, req: &str) -> String {
    let go = || -> std::io::Result<Vec<u8>> {
        let mut s = TcpStream::connect(web)?;
        s.set_read_timeout(Some(Duration::from_secs(15)))?;
        s.write_all(req.as_bytes())?;
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(k) => out.extend_from_slice(&buf[..k]),
                // closed with our hidden bytes unread: what came before stands
                Err(_) if !out.is_empty() => break,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    };
    go().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_else(|e| format!("({e})"))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [web, host, path, addr] = a.as_slice() else {
        eprintln!("usage: attack WEB HOST PATH ADDR");
        std::process::exit(2)
    };
    let path = path.trim_end_matches('/');
    let p = Arc::new(Program { seen: Mutex::new(Vec::new()), says: Mutex::new(String::new()) });
    let l = TcpListener::bind(addr).unwrap_or_else(|e| panic!("{addr}: {e}"));
    let q = p.clone();
    std::thread::spawn(move || program(l, q));

    const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
    const SWITCH: &str = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
    let (mut n, mut failed) = (0, 0);
    // `want`: the status, how many requests may reach the program, and what must not be in them
    let mut case = |what: &str, says: &str, req: String, want: u16, reach: usize, never: &[&str]| {
        n += 1;
        *p.says.lock().unwrap() = says.to_string();
        let before = p.seen.lock().unwrap().iter().filter(|b| !b.is_empty()).count();
        let got = ask(web, &req);
        std::thread::sleep(Duration::from_millis(60));
        let all: Vec<String> = p.seen.lock().unwrap().iter().filter(|b| !b.is_empty()).map(|b| String::from_utf8_lossy(b).to_ascii_lowercase()).collect();
        let new = &all[before..];
        let status: u16 = got.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let answers = got.matches("HTTP/1.1 ").count();
        let through = new.iter().find_map(|b| never.iter().find(|x| b.contains(&x.to_ascii_lowercase())));
        let good = status == want && new.len() == reach && through.is_none() && answers == 1;
        println!("{} {what}: {status}, {} at the program{}", if good { "PASS" } else { "FAIL" }, new.len(), through.map(|x| format!(", with [{}]", x.trim())).unwrap_or_default());
        if !good {
            println!("     wanted {want}, {reach} at the program, one answer (got {answers})");
            failed += 1;
        }
    };
    let head = |line: &str, fields: &str| format!("{line}\r\nHost: {host}\r\n{fields}\r\n");
    let get = |fields: &str| head(&format!("GET {path}/x HTTP/1.1"), fields);
    let get0 = |fields: &str| head(&format!("GET {path}/x HTTP/1.0"), fields);
    let post = |fields: &str| head(&format!("POST {path}/x HTTP/1.1"), fields);
    let post0 = |fields: &str| head(&format!("POST {path}/x HTTP/1.0"), fields);

    // A. an upgrade is one only when the program says 101 to the one protocol passed on
    let ws = "Connection: Upgrade\r\nUpgrade: websocket\r\n";
    case("websocket refused by the program, a request hidden behind", OK, get(ws) + HIDDEN, 200, 1, &["SMUGGLED"]);
    case("Upgrade: foo, a request hidden behind", OK, get("Connection: Upgrade\r\nUpgrade: foo\r\n") + HIDDEN, 200, 1, &["SMUGGLED", "upgrade:"]);
    case("Upgrade without Connection", OK, get("Upgrade: websocket\r\n") + HIDDEN, 200, 1, &["SMUGGLED", "upgrade:"]);
    case("h2c, which would hide every later request in HTTP/2", SWITCH, get("Connection: Upgrade, HTTP2-Settings\r\nUpgrade: h2c\r\nHTTP2-Settings: AAMAAABkAARAAAAAAAIAAAAA\r\n") + HIDDEN, 502, 1, &["SMUGGLED", "h2c", "http2-settings"]);
    case("websocket and h2c in one field", SWITCH, get("Connection: Upgrade\r\nUpgrade: websocket, h2c\r\n") + HIDDEN, 502, 1, &["SMUGGLED", "h2c"]);
    case("websocket and h2c in two fields", SWITCH, get("Connection: Upgrade\r\nUpgrade: websocket\r\nUpgrade: h2c\r\n") + HIDDEN, 502, 1, &["SMUGGLED", "h2c"]);
    case("an upgrade in HTTP/1.0 (RFC 9110 7.8: ignored)", SWITCH, get0(ws) + HIDDEN, 502, 1, &["SMUGGLED", "upgrade:"]);
    case("an upgrade by POST with a body", SWITCH, post(&format!("{ws}Content-Length: 2\r\n")) + "ab" + HIDDEN, 502, 1, &["SMUGGLED", "upgrade:"]);
    case("a 101 nobody asked for", SWITCH, get("") + HIDDEN, 502, 1, &["SMUGGLED"]);
    case("a 101 to another protocol than asked", "HTTP/1.1 101 Switching Protocols\r\nUpgrade: h2c\r\nConnection: Upgrade\r\n\r\n", get(ws) + HIDDEN, 502, 1, &["SMUGGLED"]);
    case("a 101 that names no protocol", "HTTP/1.1 101 Switching Protocols\r\n\r\n", get(ws) + HIDDEN, 502, 1, &["SMUGGLED"]);

    // B. where a request ends
    let zero = "0\r\n\r\n";
    case("HTTP/1.0, Transfer-Encoding: identity, chunked, and a length", OK, post0("Connection: keep-alive\r\nTransfer-Encoding: identity, chunked\r\nContent-Length: 29\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("HTTP/1.0 with chunked", OK, post0("Transfer-Encoding: chunked\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("HTTP/1.0 with a body and nothing that says so", OK, post0("Connection: keep-alive\r\n") + HIDDEN, 200, 1, &["SMUGGLED"]);
    case("HTTP/1.1 with a body and nothing that says so", OK, post("") + HIDDEN, 200, 1, &["SMUGGLED"]);
    for te in ["identity, chunked", "chunked, identity", "chunked, chunked", "xchunked", "\"chunked\"", "identity", "", "gzip, chunked"] {
        case(&format!("Transfer-Encoding: {te}"), OK, post(&format!("Transfer-Encoding: {te}\r\n")) + zero + HIDDEN, 501, 0, &[]);
    }
    case("two Transfer-Encoding fields", OK, post("Transfer-Encoding: identity\r\nTransfer-Encoding: chunked\r\n") + zero + HIDDEN, 501, 0, &[]);
    case("chunked and a length", OK, post("Transfer-Encoding: chunked\r\nContent-Length: 5\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("a length and chunked", OK, post("Content-Length: 5\r\nTransfer-Encoding: chunked\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("a space before the colon", OK, post("Transfer-Encoding : chunked\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("a folded line", OK, post("Transfer-Encoding:\r\n chunked\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("a bare CR in a field", OK, post("X: a\rTransfer-Encoding: chunked\r\n") + zero + HIDDEN, 400, 0, &[]);
    case("a control character after chunked", OK, post("Transfer-Encoding: chunked\x0b\r\n") + zero + HIDDEN, 400, 0, &[]);
    for cl in ["+5", "-1", "0x5", "5 5", "5, 6", "", "99999999999999999999"] {
        case(&format!("Content-Length: {cl}"), OK, post(&format!("Content-Length: {cl}\r\n")) + "abcde" + HIDDEN, 400, 0, &[]);
    }
    case("two lengths", OK, post("Content-Length: 5\r\nContent-Length: 0\r\n") + "abcde" + HIDDEN, 400, 0, &[]);
    case("a length, a request behind it", OK, post("Content-Length: 5\r\n") + "abcde" + HIDDEN, 200, 1, &["SMUGGLED"]);
    case("chunked, a request behind it", OK, post("Transfer-Encoding: chunked\r\n") + "5\r\nabcde\r\n" + zero + HIDDEN, 200, 1, &["SMUGGLED"]);
    case("Transfer_Encoding and Content_Length, which some programs read as the real ones", OK, post("Transfer_Encoding: chunked\r\nContent_Length: 5\r\nContent-Length: 2\r\n") + "ab" + HIDDEN, 200, 1, &["SMUGGLED", "transfer_encoding", "content_length"]);
    case("X_Forwarded_For, a false asker", OK, get("X_Forwarded_For: 6.6.6.6\r\nX.Forwarded.Proto: https\r\nProxy: http://6.6.6.6\r\n"), 200, 1, &["6.6.6.6", "x.forwarded"]);
    case("CONNECT", OK, head("CONNECT 127.0.0.1:22 HTTP/1.1", "") + HIDDEN, 400, 0, &[]);
    case("CONNECT to a path", OK, head(&format!("CONNECT {path}/x HTTP/1.1"), "") + HIDDEN, 405, 0, &[]);
    // the program's own answer may lie too
    case("an answer with chunked and a length", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n0\r\n\r\nHTTP/1.1 200 OK\r\n\r\n", get(""), 502, 1, &[]);
    case("an answer longer than it says", "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokHTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nevil", get(""), 200, 1, &[]);

    // C. nothing is kept from one asker for another (phai-web has no cache: each asks the program)
    let body = |r: &str| r.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    *p.says.lock().unwrap() = "HTTP/1.1 200 OK\r\nCache-Control: public, max-age=600\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n00{n}\r\n0\r\n\r\n".to_string();
    // the connections so far are over 99, so `00{n}` is five characters
    while p.seen.lock().unwrap().len() < 100 {
        p.seen.lock().unwrap().push(Vec::new());
    }
    let (one, two) = (ask(web, &get("Cookie: who=a\r\n")), ask(web, &get("Cookie: who=b\r\n")));
    let good = one.contains(" 200 ") && two.contains(" 200 ") && body(&one) != body(&two);
    println!("{} the same address asked by two people: each has the program's own answer", if good { "PASS" } else { "FAIL" });
    n += 1;
    failed += !good as i32;
    println!("{} of {n} passed", n - failed);
    std::process::exit(failed.min(100))
}
