//! The answering side (`Tls::accept`) for programs people really use: an authority and a
//! certificate for `localhost` and 127.0.0.1 made fresh (keys from the system's random), the
//! authority written as `DIR/ca.pem` for the client to trust, then COUNT connections served on
//! 127.0.0.1:PORT, each answered with an HTTP/1.1 page saying what was agreed, and a line here
//! saying the same or why it was refused.
//! `cargo run -p phai-tls --example tls-serve -- DIR PORT COUNT`, then for example
//! `openssl s_client -connect 127.0.0.1:PORT -CAfile DIR/ca.pem -verify_return_error -verify_hostname localhost`
//! or `curl --cacert DIR/ca.pem https://localhost:PORT/` (Windows: Schannel).
use phai_tls::server::ServerConfig;
use phai_tls::x509::{key_from, make_ca_limited, make_server_days, pem};
use phai_tls::Tls;
use std::io::{Read, Write};

fn key() -> [u8; 32] {
    let mut r = [0u8; 32];
    phai_tls::client::fill_random(&mut r);
    key_from(r)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = a.get(1).expect("a folder").clone();
    let port = a.get(2).map(String::as_str).unwrap_or("8443");
    let count: usize = a.get(3).and_then(|c| c.parse().ok()).unwrap_or(1);
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let cn = "Phai Test CA (tls-serve)";
    let mut serial = [0u8; 16];
    phai_tls::client::fill_random(&mut serial);
    serial[0] &= 0x7f;
    let ca = make_ca_limited(cn, key(), serial, now, None).unwrap();
    serial[15] ^= 1;
    let srv = make_server_days(cn, &ca.key, key(), &["localhost".into()], &["127.0.0.1".parse().unwrap()], serial, now, 1).unwrap();
    std::fs::write(format!("{dir}/ca.pem"), pem(&ca.der)).unwrap();
    let cfg = ServerConfig { chain: vec![srv.der, ca.der], key: srv.key, alpn: vec!["h2-not".into(), "http/1.1".into()] };
    let l = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    println!("ready on 127.0.0.1:{port}, the authority in {dir}/ca.pem");
    for (i, s) in l.incoming().take(count).enumerate() {
        let s = s.unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        match Tls::accept(s, &cfg) {
            Ok(mut t) => {
                let said = format!("TLS 1.3 suite {:04x} group {:04x} alpn {:?}", t.suite, t.group, t.alpn);
                // read what the client asks (a request, or nothing): up to an empty line or its end
                let mut asked = Vec::new();
                let mut b = [0u8; 4096];
                while !asked.windows(4).any(|w| w == b"\r\n\r\n") && asked.len() < 65536 {
                    match t.read(&mut b) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => asked.extend_from_slice(&b[..n]),
                    }
                }
                let first = String::from_utf8_lossy(asked.split(|&c| c == b'\n').next().unwrap_or(&[])).trim().to_string();
                println!("connection {i}: {said}; asked {first:?}");
                let body = format!("{said}\n");
                let _ = t.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
                let _ = t.send_close();
            }
            Err(e) => println!("connection {i}: refused: {e}"),
        }
    }
}
