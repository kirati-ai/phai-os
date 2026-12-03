//! Session tickets against a real server: `tls-resume HOST [PORT] [PATH]`. A full handshake and a
//! GET, which brings the server's tickets (NewSessionTicket); then a new connection offering the
//! first ticket (RFC 8446 2.2), timed, and a GET over it. Roots as tls-get (PHAI_TLS_ROOTS=FILE.pem).
use std::io::{Read, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let host = a.get(1).cloned().unwrap_or("www.google.com".into());
    let port = a.get(2).cloned().unwrap_or("443".into());
    let path = a.get(3).cloned().unwrap_or("/".into());
    let verify = || match std::env::var_os("PHAI_TLS_ROOTS") {
        Some(f) => {
            let t = std::fs::read_to_string(f).expect("roots");
            phai_tls::Verify::Roots(phai_tls::cert::pem_certificates(&t).iter().filter_map(|d| phai_tls::cert::Cert::parse(d)).collect())
        }
        None => phai_tls::Verify::system(),
    };
    let get = |t: &mut phai_tls::Tls<std::net::TcpStream>| -> String {
        write!(t, "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: phai-tls/0.1 (a ticket test)\r\nConnection: close\r\n\r\n").expect("write");
        let mut body = Vec::new();
        let _ = t.read_to_end(&mut body);
        let text = String::from_utf8_lossy(&body);
        let first = text.lines().next().unwrap_or("").to_string();
        let reused = text.lines().find(|l| l.starts_with("New, ") || l.starts_with("Reused, ")).unwrap_or("").to_string();
        format!("{first:?} {} bytes {reused}", body.len())
    };
    let tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    let t0 = std::time::Instant::now();
    let mut t = phai_tls::Tls::connect(tcp, &host, verify()).unwrap_or_else(|e| {
        eprintln!("tls-resume: {e}");
        std::process::exit(1);
    });
    let full_ms = t0.elapsed().as_millis();
    let first = get(&mut t);
    println!("full: {full_ms} ms, suite {:04x}, {} certificate(s); {first}; tickets: {:?}", t.suite, t.certificates.len(), t.tickets);
    let Some(ticket) = t.tickets.first().cloned() else {
        println!("no ticket from {host}");
        return;
    };
    let tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    let t0 = std::time::Instant::now();
    match phai_tls::Tls::resume(tcp, &host, verify(), &ticket) {
        Ok(mut r) => {
            let ms = t0.elapsed().as_millis();
            let second = get(&mut r);
            println!("again: {ms} ms, suite {:04x}, resumed {}, group {:04x}; {second}", r.suite, r.resumed, r.group);
        }
        Err(e) => println!("again: {e}"),
    }
}
