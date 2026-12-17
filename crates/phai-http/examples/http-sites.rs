//! phai-http's certificate, the asking side against real sites: over phai-tls (the machine's roots),
//! one connection carries GET / then HEAD / (RFC 9112 9.3) with Accept-Encoding as a browser sends
//! it, and each body is decoded (RFC 9110 8.4) within a limit. Writes one line per site.
//! `cargo run -p phai-http --example http-sites [HOST...]`

use phai_http::client::{decode, Conn};
use phai_tls::client::{connect_tls, Config};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const SITES: &[&str] = &[
    "phai-erp.monrak.net",
    "www.thairath.co.th",
    "pantip.com",
    "www.sanook.com",
    "www.gov.go.th",
    "www.rd.go.th",
    "www.youtube.com",
    "shopee.co.th",
    "www.lazada.co.th",
    "line.me",
    "www.kasikornbank.com",
    "www.scb.co.th",
    "th.wikipedia.org",
    "www.google.com",
    "github.com",
];

const HEADERS: &[(&str, &str)] = &[("User-Agent", "phai-http-test/1.0"), ("Accept", "text/html,*/*;q=0.8"), ("Accept-Encoding", "gzip, deflate, br, zstd"), ("Accept-Language", "th,en;q=0.8")];

fn one(host: &str) -> Result<String, String> {
    let to = (host, 443).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
    let s = TcpStream::connect_timeout(&to, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let cfg = Config { alpn: vec![b"http/1.1".to_vec()], ..Config::default() };
    let tls = connect_tls(s, host, &cfg).map_err(|e| e.to_string())?;
    let mut c = Conn::new(tls);
    let t = Instant::now();
    let a = c.exchange("GET", "/", host, HEADERS, b"").map_err(|e| format!("GET: {e:?}"))?;
    let res = &a.response;
    let enc = res.header("content-encoding").unwrap_or("-").to_string();
    let body = decode(res, 64 << 20).map_err(|e| format!("decode {enc}: {e:?}"))?;
    let framing = if res.header("transfer-encoding").is_some() { "chunked" } else if res.header("content-length").is_some() { "length" } else { "close/none" };
    let mut line = format!("GET {} {framing}, {enc} {} -> {} bytes ({} ms)", res.status, res.body.len(), body.len(), t.elapsed().as_millis());
    if c.reusable() {
        let t = Instant::now();
        match c.exchange("HEAD", "/", host, HEADERS, b"") {
            Ok(h) => line += &format!("; HEAD {} on the same connection ({} ms)", h.response.status, t.elapsed().as_millis()),
            Err(e) => line += &format!("; HEAD on the same connection failed: {e:?}"),
        }
    } else {
        line += "; the server closed the connection";
    }
    Ok(line)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sites: Vec<&str> = if args.is_empty() { SITES.to_vec() } else { args.iter().map(String::as_str).collect() };
    let (mut ok, mut reused, mut decoded) = (0, 0, 0);
    for host in &sites {
        let r = one(host);
        match &r {
            Ok(s) => {
                ok += 1;
                reused += s.contains("on the same connection (") as usize;
                decoded += !s.contains(", - ") as usize;
                println!("{host}\n  ok: {s}");
            }
            Err(e) => println!("{host}\n  FAILED: {e}"),
        }
    }
    println!("sites: {} asked, {ok} answered; a second request on the same connection {reused}; bodies with a content coding decoded {decoded}", sites.len());
}
