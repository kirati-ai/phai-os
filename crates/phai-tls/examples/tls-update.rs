//! KeyUpdate against a real server: `tls-update HOST [PATH]`. Right after the handshake it renews
//! its own keys and asks the server to renew too (RFC 8446 4.6.3), then sends GET over the new keys
//! and reads the answer: a server that took it answers, and its KeyUpdate shows in the count.
use std::io::{Read, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let host = a.get(1).cloned().unwrap_or("www.google.com".into());
    let path = a.get(2).cloned().unwrap_or("/".into());
    let tcp = std::net::TcpStream::connect(format!("{host}:443")).expect("connect");
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(20))).ok();
    let verify = match std::env::var_os("PHAI_TLS_ROOTS") {
        Some(f) => {
            let t = std::fs::read_to_string(f).expect("roots");
            phai_tls::Verify::Roots(phai_tls::cert::pem_certificates(&t).iter().filter_map(|d| phai_tls::cert::Cert::parse(d)).collect())
        }
        None => phai_tls::Verify::system(),
    };
    let mut t = phai_tls::Tls::connect_alpn(tcp, &host, verify, &["http/1.1"]).unwrap_or_else(|e| {
        eprintln!("tls-update: {e}");
        std::process::exit(1);
    });
    t.update_keys(true).expect("key update");
    write!(t, "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls/0.1 (a KeyUpdate test)\r\nConnection: close\r\n\r\n").expect("write");
    let mut body = Vec::new();
    let r = t.read_to_end(&mut body);
    let first = String::from_utf8_lossy(&body).lines().next().unwrap_or("").to_string();
    println!("{host}: suite {:04x}, ALPN {:?}, updates from the server {}, made by us {}, {} bytes, first line {first:?}, end {:?}", t.suite, t.alpn, t.updates.0, t.updates.1, body.len(), r.err().map(|e| e.to_string()));
}
