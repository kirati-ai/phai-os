//! Fetches a page over TLS 1.3 with phai-tls: `tls-get HOST PORT [PATH]`. The certificate is not
//! checked yet (Verify::None): for tests against a server this machine runs.
use std::io::{Read, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (host, port) = (a.get(1).cloned().unwrap_or("127.0.0.1".into()), a.get(2).cloned().unwrap_or("4433".into()));
    let path = a.get(3).cloned().unwrap_or("/".into());
    let tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    let t0 = std::time::Instant::now();
    let mut t = match phai_tls::Tls::connect(tcp, &host, phai_tls::Verify::None) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("tls-get: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("tls-get: TLS 1.3 with suite {:04x} in {} ms, {} certificate(s)", t.suite, t0.elapsed().as_millis(), t.certificates.len());
    write!(t, "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls/0.1 (a TLS 1.3 test)\r\nConnection: close\r\n\r\n").expect("write");
    let mut body = Vec::new();
    let _ = t.read_to_end(&mut body);
    print!("{}", String::from_utf8_lossy(&body));
}
