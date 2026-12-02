//! Fetches a page over TLS 1.3 with phai-tls: `tls-get HOST PORT [PATH]`. The server is checked
//! against the system's roots (PHAI_TLS_ROOTS=FILE.pem for others; PHAI_TLS_NOVERIFY=1 not at all).
use std::io::{Read, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (host, port) = (a.get(1).cloned().unwrap_or("127.0.0.1".into()), a.get(2).cloned().unwrap_or("4433".into()));
    let path = a.get(3).cloned().unwrap_or("/".into());
    let tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    let t0 = std::time::Instant::now();
    // PHAI_TLS_ROOTS=FILE.pem: check the server against those roots; PHAI_TLS_NOVERIFY=1: do not check
    let verify = if std::env::var_os("PHAI_TLS_NOVERIFY").is_some() {
        phai_tls::Verify::None
    } else if let Some(f) = std::env::var_os("PHAI_TLS_ROOTS") {
        let t = std::fs::read_to_string(f).expect("roots");
        phai_tls::Verify::Roots(phai_tls::cert::pem_certificates(&t).iter().filter_map(|d| phai_tls::cert::Cert::parse(d)).collect())
    } else {
        phai_tls::Verify::system()
    };
    let mut t = match phai_tls::Tls::connect(tcp, &host, verify) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("tls-get: {e}");
            std::process::exit(1);
        }
    };
    if let Some(dir) = std::env::var_os("PHAI_TLS_DUMP") {
        for (i, c) in t.certificates.iter().enumerate() {
            std::fs::write(std::path::Path::new(&dir).join(format!("{host}-{i}.der")), c).expect("dump");
        }
        if let Some(r) = &t.root {
            std::fs::write(std::path::Path::new(&dir).join(format!("{host}-root.der")), r).expect("dump");
        }
    }
    eprintln!("tls-get: TLS 1.3 with suite {:04x}, group {:04x}, in {} ms, {} certificate(s)", t.suite, t.group, t0.elapsed().as_millis(), t.certificates.len());
    write!(t, "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls/0.1 (a TLS 1.3 test)\r\nConnection: close\r\n\r\n").expect("write");
    let mut body = Vec::new();
    let _ = t.read_to_end(&mut body);
    print!("{}", String::from_utf8_lossy(&body));
}
