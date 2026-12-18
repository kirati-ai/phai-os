//! One HTTPS GET through phai-tls, printing the status line and Location: to see how a site
//! answers phai-tls's ClientHello (a bot check by fingerprint sends it elsewhere).
//! `cargo run -p phai-tls --example probe -- HOST [PATH] [ALPN]` (ALPN default http/1.1)

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let host = args.get(1).expect("HOST").clone();
    let path = args.get(2).cloned().unwrap_or("/".into());
    let tcp = TcpStream::connect((host.as_str(), 443)).expect("connect");
    tcp.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let alpn: Vec<Vec<u8>> = args.get(3).map(|a| a.split(',').map(|p| p.as_bytes().to_vec()).collect()).unwrap_or(vec![b"http/1.1".to_vec()]);
    let h2 = alpn.first().is_some_and(|a| a == b"h2");
    let cfg = phai_tls::client::Config { alpn, ..Default::default() };
    let mut s = match phai_tls::client::connect_tls(tcp, &host, &cfg) {
        Ok(s) => s,
        Err(e) => return println!("{host}: handshake: {e}"),
    };
    if h2 {
        // only what the server chose: an h2 connection needs its own client
        return println!("{host}: ALPN chose {:?}, TLS {:x}", s.alpn.as_deref().map(String::from_utf8_lossy), s.version);
    }
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\r\nAccept: text/html,application/xhtml+xml,*/*;q=0.8\r\nAccept-Language: th,en;q=0.8\r\nConnection: close\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while buf.len() < 16384 {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    for line in head.lines() {
        let l = line.to_ascii_lowercase();
        if l.starts_with("http/") || l.starts_with("location:") || l.starts_with("server:") {
            println!("{host}{path}: {line}");
        }
    }
    println!("{host}: TLS {:x}, suite {:x}, group {:x}, certificate compressed: {}", s.version, s.tls().suite, s.tls().group, s.tls().certificate_compressed);
}
