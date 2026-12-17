//! `cargo run -p phai-tls --example get -- HOST [PATH]`: one GET over TLS 1.3, what it took.
use std::io::{Read, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let host = a.get(1).map(String::as_str).unwrap_or("example.com");
    let path = a.get(2).map(String::as_str).unwrap_or("/");
    let t = std::time::Instant::now();
    let tcp = std::net::TcpStream::connect((host, 443)).expect("tcp");
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(15))).unwrap();
    let cfg = phai_tls::Config { alpn: vec![b"http/1.1".to_vec()], ..Default::default() };
    match phai_tls::connect(tcp, host, &cfg) {
        Ok(mut s) => {
            let hs = t.elapsed();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            let mut body = Vec::new();
            let r = s.read_to_end(&mut body);
            let first = String::from_utf8_lossy(&body).lines().next().unwrap_or("").to_string();
            println!("{host}: {} alpn={:?} handshake {:?} total {:?} bytes {} | {first} {:?}", s.describe(), s.alpn.as_deref().map(String::from_utf8_lossy), hs, t.elapsed(), body.len(), r.err());
        }
        Err(e) => println!("{host}: ERROR {e}"),
    }
}
