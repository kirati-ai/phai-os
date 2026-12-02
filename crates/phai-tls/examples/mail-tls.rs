//! Opens TLS to a mail server as สารไผ่ will: `mail-tls HOST PORT smtp|imap|pop3|smtps|imaps|pop3s`.
//! smtp, imap and pop3 start plain and ask for TLS (STARTTLS, STLS); the ones ending in s are TLS
//! from the first byte. Over TLS it asks what the server offers (EHLO, CAPABILITY, CAPA), prints it
//! and says goodbye; nothing is logged in to. Roots as tls-get: PHAI_TLS_ROOTS=FILE.pem.
use phai_tls::starttls;
use std::io::Write;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("mail-tls HOST PORT smtp|imap|pop3|smtps|imaps|pop3s");
        std::process::exit(2);
    }
    let (host, port, kind) = (&a[1], &a[2], a[3].as_str());
    let mut tcp = std::net::TcpStream::connect(format!("{host}:{port}")).expect("connect");
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(20))).ok();
    let verify = if let Some(f) = std::env::var_os("PHAI_TLS_ROOTS") {
        let t = std::fs::read_to_string(f).expect("roots");
        phai_tls::Verify::Roots(phai_tls::cert::pem_certificates(&t).iter().filter_map(|d| phai_tls::cert::Cert::parse(d)).collect())
    } else {
        phai_tls::Verify::system()
    };
    let fail = |e: phai_tls::Error| -> ! {
        eprintln!("mail-tls: {e}");
        std::process::exit(1);
    };
    let before = match kind {
        "smtp" => starttls::smtp(&mut tcp, "phai.local").map(|l| format!("EHLO before TLS: {}", l.join(" | "))),
        "imap" => starttls::imap(&mut tcp).map(|g| format!("greeting: {g}")),
        "pop3" => starttls::pop3(&mut tcp).map(|g| format!("greeting: {g}")),
        _ => Ok("TLS from the first byte".into()),
    }
    .unwrap_or_else(|e| fail(e));
    println!("{before}");
    let t0 = std::time::Instant::now();
    let mut t = phai_tls::Tls::connect(tcp, host, verify).unwrap_or_else(|e| fail(e));
    println!("TLS 1.3, suite {:04x}, group {:04x}, {} ms, {} certificate(s), checked", t.suite, t.group, t0.elapsed().as_millis(), t.certificates.len());
    let r = match kind {
        "smtp" | "smtps" => (|| {
            if kind == "smtps" {
                starttls::smtp_reply(&mut t)?;
            }
            t.write_all(b"EHLO phai.local\r\n")?;
            let (code, l) = starttls::smtp_reply(&mut t)?;
            println!("EHLO over TLS: {code} {}", l.join(" | "));
            t.write_all(b"QUIT\r\n")?;
            let (code, l) = starttls::smtp_reply(&mut t)?;
            println!("QUIT: {code} {}", l.join(" "));
            Ok(())
        })(),
        "imap" | "imaps" => (|| {
            if kind == "imaps" {
                println!("greeting: {}", starttls::read_line(&mut t)?);
            }
            t.write_all(b"P2 CAPABILITY\r\nP3 LOGOUT\r\n")?;
            loop {
                let l = starttls::read_line(&mut t)?;
                println!("{l}");
                if l.starts_with("P3 ") {
                    return Ok(());
                }
            }
        })(),
        _ => (|| {
            if kind == "pop3s" {
                println!("greeting: {}", starttls::read_line(&mut t)?);
            }
            t.write_all(b"CAPA\r\n")?;
            let mut caps = Vec::new();
            let first = starttls::read_line(&mut t)?;
            if first.starts_with("+OK") {
                loop {
                    let l = starttls::read_line(&mut t)?;
                    if l == "." {
                        break;
                    }
                    caps.push(l);
                }
            }
            println!("CAPA over TLS: {first} {}", caps.join(" | "));
            t.write_all(b"QUIT\r\n")?;
            println!("QUIT: {}", starttls::read_line(&mut t)?);
            Ok(())
        })(),
    };
    r.unwrap_or_else(|e: phai_tls::Error| fail(e));
}
