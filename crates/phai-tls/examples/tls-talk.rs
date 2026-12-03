//! A long talk over TLS 1.3, for KeyUpdate and ALPN: `tls-talk HOST PORT [ALPN...]`. Prints each
//! line the server sends; to a line "say" it answers "client: LINE N"; at the end, how many key
//! updates came from the server and how many it made. Roots as tls-get (PHAI_TLS_ROOTS=FILE.pem).
use std::io::{BufRead, Write};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (host, port) = (a.get(1).cloned().unwrap_or("localhost".into()), a.get(2).cloned().unwrap_or("4433".into()));
    let alpn: Vec<&str> = a.iter().skip(3).map(String::as_str).collect();
    let tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    let verify = match std::env::var_os("PHAI_TLS_ROOTS") {
        Some(f) => {
            let t = std::fs::read_to_string(f).expect("roots");
            phai_tls::Verify::Roots(phai_tls::cert::pem_certificates(&t).iter().filter_map(|d| phai_tls::cert::Cert::parse(d)).collect())
        }
        None => phai_tls::Verify::system(),
    };
    let t = phai_tls::Tls::connect_alpn(tcp, &host, verify, &alpn).unwrap_or_else(|e| {
        eprintln!("tls-talk: {e}");
        std::process::exit(1);
    });
    println!("suite {:04x}, ALPN {:?}", t.suite, t.alpn);
    let mut r = std::io::BufReader::new(t);
    r.get_mut().write_all(b"client: hello\n").expect("write");
    let mut n = 0;
    let mut line = String::new();
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                println!("read: {e}");
                break;
            }
        }
        let l = line.trim_end();
        println!("server: {l} (updates {:?})", r.get_ref().updates);
        if l == "say" {
            n += 1;
            let msg = format!("client: line {n} after {:?} updates\n", r.get_ref().updates);
            r.get_mut().write_all(msg.as_bytes()).expect("write after an update");
            if n == 1 {
                // and one of our own, asking the server to renew too; each part apart in time, so a
                // server that reads only when its socket has more (s_server) sees each one
                std::thread::sleep(std::time::Duration::from_millis(500));
                r.get_mut().update_keys(true).expect("update");
                std::thread::sleep(std::time::Duration::from_millis(500));
                r.get_mut().write_all(b"client: after my own update\n").expect("write");
            }
        }
    }
    println!("done: updates from the server {}, made by us {}", r.get_ref().updates.0, r.get_ref().updates.1);
}
