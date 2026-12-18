//! phai-tls's certificate, part 2: real servers. Every site of phai-browser's docs/sites.md, by both
//! asking sides (`phai_tls::connect`, the browser's and PHS's, TLS 1.3 alone and TLS 1.2 alone; and
//! `Tls::connect`, TLS 1.3, mail's and Phai Server's), each with its certificate chain proven up to
//! the machine's roots and the whole host name checked; then a GET / and its status line. After
//! them, badssl.com's servers that must be refused (expired, another name, self-signed, an
//! untrusted root, TLS 1.0/1.1, revoked) and those that must open (ECDSA P-256/P-384, RSA 2048 to
//! 8192). Nothing is sent but a ClientHello and `GET /`.
//!
//! `cargo run -p phai-tls --example tls-sites [HOST...]` (no hosts: the lists below)

use phai_tls::{cert, Config, Tls, Verify, Versions};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// phai-browser/docs/sites.md (2026-12-11): the sites Thai people use.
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
];

/// badssl.com (a site made to test clients): (host, port, must it open).
const BADSSL: &[(&str, u16, bool)] = &[
    ("expired.badssl.com", 443, false),
    ("wrong.host.badssl.com", 443, false),
    ("self-signed.badssl.com", 443, false),
    ("untrusted-root.badssl.com", 443, false),
    ("revoked.badssl.com", 443, false),
    ("no-subject.badssl.com", 443, false),
    ("tls-v1-0.badssl.com", 1010, false),
    ("tls-v1-1.badssl.com", 1011, false),
    ("rc4.badssl.com", 443, false),
    ("3des.badssl.com", 443, false),
    ("null.badssl.com", 443, false),
    ("dh2048.badssl.com", 443, false),
    ("static-rsa.badssl.com", 443, false),
    ("tls-v1-2.badssl.com", 1012, true),
    ("ecc256.badssl.com", 443, true),
    ("ecc384.badssl.com", 443, true),
    ("rsa2048.badssl.com", 443, true),
    ("rsa4096.badssl.com", 443, true),
    ("rsa8192.badssl.com", 443, false), // its certificate expired (Windows' Schannel: SEC_E_CERT_EXPIRED, 2026-12-17)
    ("sha256.badssl.com", 443, true),
    ("sha384.badssl.com", 443, false), // its certificate expired (Windows' Schannel: SEC_E_CERT_EXPIRED, 2026-12-17)
    ("sha512.badssl.com", 443, false), // its certificate expired (Windows' Schannel: SEC_E_CERT_EXPIRED, 2026-12-17)
];

fn tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let addr = (host, port).to_socket_addrs().map_err(|e| format!("DNS: {e}"))?.next().ok_or("DNS: no address")?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| format!("TCP: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(15))).ok();
    s.set_write_timeout(Some(Duration::from_secs(15))).ok();
    Ok(s)
}

/// The status line of `GET /`.
fn get<S: Read + Write>(s: &mut S, host: &str) -> String {
    let _ = s.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls\r\nAccept: */*\r\nConnection: close\r\n\r\n").as_bytes());
    let mut b = vec![0u8; 512];
    let mut n = 0;
    while n < 12 {
        match s.read(&mut b[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("(no answer)").to_string()
}

/// `phai_tls::connect` with one version: Ok(what was agreed and the status), or the error.
fn by_connect(host: &str, port: u16, versions: Versions) -> Result<String, String> {
    let t = Instant::now();
    let s = tcp(host, port)?;
    let cfg = Config { alpn: vec![b"http/1.1".to_vec()], versions, ..Default::default() };
    let mut st = phai_tls::connect(s, host, &cfg).map_err(|e| e.to_string())?;
    let hs = t.elapsed();
    let status = get(&mut st, host);
    Ok(format!("{} ({} ms) {status}", st.describe(), hs.as_millis()))
}

/// `phai_tls::connect` with revocation Hard: the responder asked before the handshake ends.
fn by_connect_hard(host: &str, port: u16) -> Result<String, String> {
    let s = tcp(host, port)?;
    let cfg = Config { alpn: vec![b"http/1.1".to_vec()], revocation: phai_tls::Revocation::Hard, ..Default::default() };
    let st = phai_tls::connect(s, host, &cfg).map_err(|e| e.to_string())?;
    Ok(st.describe())
}

/// Twice by `connect_tls` (both versions offered, h2 and http/1.1 as a browser offers): the first
/// connection's ticket given to the second, which must resume (TLS 1.3 servers that give tickets).
fn resumed(host: &str, port: u16) -> Result<String, String> {
    let alpn = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let cfg = Config { alpn: alpn.clone(), ..Default::default() };
    let mut st = phai_tls::client::connect_tls(tcp(host, port)?, host, &cfg).map_err(|e| e.to_string())?;
    let chose = st.alpn.clone().map(|a| String::from_utf8_lossy(&a).into_owned());
    // tickets come after the handshake: read until one has (or a second passes)
    st.get_ref().set_read_timeout(Some(std::time::Duration::from_secs(1))).ok();
    let mut b = [0u8; 1];
    let deadline = Instant::now();
    while st.tickets().is_empty() && deadline.elapsed().as_secs() < 2 {
        if st.read(&mut b).is_err() {
            break;
        }
    }
    let Some(ticket) = st.tickets().last().cloned() else { return Ok(format!("ALPN {chose:?}; no ticket given")) };
    let cfg = Config { alpn, ticket: Some(ticket), ..Default::default() };
    let t = Instant::now();
    let st2 = phai_tls::client::connect_tls(tcp(host, port)?, host, &cfg).map_err(|e| e.to_string())?;
    Ok(format!("ALPN {chose:?}; second connection resumed: {} ({} ms)", st2.resumed(), t.elapsed().as_millis()))
}

/// `Tls::connect` (TLS 1.3 only) on the same roots.
fn by_tls(host: &str, port: u16, roots: &[cert::Cert]) -> Result<String, String> {
    let t = Instant::now();
    let s = tcp(host, port)?;
    let mut st = Tls::connect_alpn(s, host, Verify::Roots(roots.to_vec()), &["http/1.1"]).map_err(|e| e.to_string())?;
    let hs = t.elapsed();
    let status = get(&mut st, host);
    Ok(format!("TLS 1.3 {:04x} ({} ms) {status}", st.suite, hs.as_millis()))
}

fn short(r: &Result<String, String>) -> String {
    match r {
        Ok(s) => format!("ok: {s}"),
        Err(e) => format!("REFUSED: {}", e.chars().take(140).collect::<String>()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sites: Vec<&str> = if args.is_empty() { SITES.to_vec() } else { args.iter().map(String::as_str).collect() };
    // the machine's roots for both sides (Windows' ROOT store, or the system's bundle)
    let roots: Vec<cert::Cert> = cert::system_roots();
    println!("roots: {} (one reader for both sides)", roots.len());
    println!();
    let (mut n13, mut n12, mut ntls, mut answered, mut none12, mut nboth, mut nresumed) = (0, 0, 0, 0, 0, 0, 0);
    for host in &sites {
        let r13 = by_connect(host, 443, Versions::Only13);
        let r12 = by_connect(host, 443, Versions::Only12);
        let rt = by_tls(host, 443, &roots);
        // both offered in one hello, as PHS and the browser connect (Config's default)
        let rb = by_connect(host, 443, Versions::Both);
        let rr = resumed(host, 443);
        nresumed += rr.as_ref().is_ok_and(|s| s.contains("resumed: true")) as usize;
        nboth += rb.is_ok() as usize;
        let dns = matches!(&r13, Err(e) if e.starts_with("DNS") || e.starts_with("TCP"));
        if !dns {
            answered += 1;
        }
        n13 += r13.is_ok() as usize;
        n12 += r12.is_ok() as usize;
        ntls += rt.is_ok() as usize;
        if !dns && r12.as_ref().is_err_and(|e| e.contains("protocol_version") || e.contains("handshake_failure")) {
            none12 += 1;
        }
        println!("{host}\n  1.3 connect   {}\n  1.2 connect   {}\n  1.3 Tls       {}\n  both          {}\n  resume        {}", short(&r13), short(&r12), short(&rt), short(&rb), short(&rr));
    }
    println!();
    println!("sites: {} asked, {answered} answered; TLS 1.3 by connect {n13}, by Tls {ntls}; TLS 1.2 by connect {n12} ({none12} servers refuse 1.2 itself); both offered {nboth}; resumed by a ticket {nresumed}", sites.len());
    if !args.is_empty() {
        return;
    }
    println!();
    let (mut right, mut all) = (0, 0);
    for &(host, port, should) in BADSSL {
        // revocation, Soft (the default): a first connection does not wait for the responder and
        // may go through while it is asked on the side; once it has answered, every connection
        // is refused. Hard waits and refuses the first one already.
        if host.starts_with("revoked.") {
            let first = by_connect(host, port, Versions::Both);
            let settled = phai_tls::client::revoke::settle(std::time::Duration::from_secs(20));
            let hard = by_connect_hard(host, port);
            println!("{host}: first Soft connection {} (answer on the side {}), Hard {}", short(&first), if settled { "came" } else { "still waited for" }, short(&hard));
            all += 1;
            let hard_ok = matches!(&hard, Err(e) if e.contains("revoked"));
            right += hard_ok as usize;
            println!("{} {host}:{port} Hard refuses at once", if hard_ok { "RIGHT" } else { "WRONG" });
        }
        // each case by both versions: refused means refused by both; opens means opens by one
        let r13 = by_connect(host, port, Versions::Only13);
        let r12 = by_connect(host, port, Versions::Only12);
        let rb = by_connect(host, port, Versions::Both);
        // offering both opens exactly when one of them alone opens
        let opened = (r13.is_ok() || r12.is_ok()) && rb.is_ok();
        let agree = rb.is_ok() == (r13.is_ok() || r12.is_ok());
        let dns = matches!(&r12, Err(e) if e.starts_with("DNS") || e.starts_with("TCP")) && matches!(&r13, Err(e) if e.starts_with("DNS") || e.starts_with("TCP"));
        all += 1;
        let ok = opened == should && agree;
        right += ok as usize;
        println!("{} {host}:{port} must {}\n  1.3  {}\n  1.2  {}\n  both {}", if ok { "RIGHT" } else if dns { "NO ANSWER" } else { "WRONG" }, if should { "open" } else { "be refused" }, short(&r13), short(&r12), short(&rb));
    }
    println!();
    println!("badssl.com: {right} of {all} as they must be");
}
