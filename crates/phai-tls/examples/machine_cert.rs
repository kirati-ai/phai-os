//! บร4's reference check: an office's authority, a machine's certificate (clientAuth) and two
//! revocation lists (empty; naming the machine), written as PEM for OpenSSL to judge as phai-tls
//! does (`openssl verify -purpose sslclient -crl_check`, `openssl crl -verify`); then, with
//! `serve`, phai-tls's server asking for a client certificate on 127.0.0.1:PORT, saying what it
//! saw, for `openssl s_client -cert`. `cargo run -p phai-tls --example machine_cert -- DIR [serve PORT]`
use phai_tls::cert::{check_client, Cert, Crl};
use phai_tls::server::ServerConfig;
use phai_tls::x509::{key_from, make_ca_limited, make_client, make_crl, make_server_days, pem, pem_crl, pem_key, Limits};
use phai_tls::Tls;
use std::io::{Read, Write};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = a.get(1).expect("a folder").clone();
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let cn = "Phai Office CA phai-srv";
    let ca = make_ca_limited(cn, key_from([5; 32]), [3; 16], now, Some(&Limits::office("office.example", "phai-srv"))).unwrap();
    let desk_key = key_from([6; 32]);
    let desk = make_client(cn, &ca.key, &phai_crypto::p256::public_key(&desk_key).unwrap(), "desk-01.local", [7; 16], now, 90).unwrap();
    let srv = make_server_days(cn, &ca.key, key_from([8; 32]), &["phai-srv".into()], &[], [9; 16], now, 90).unwrap();
    std::fs::write(format!("{dir}/ca.pem"), pem(&ca.der)).unwrap();
    std::fs::write(format!("{dir}/desk.pem"), pem(&desk)).unwrap();
    std::fs::write(format!("{dir}/desk.key"), pem_key(&desk_key).unwrap()).unwrap();
    let empty = make_crl(cn, &ca.key, &[], 1, now, now + 86400).unwrap();
    let revoked = make_crl(cn, &ca.key, &[(vec![7; 16], now)], 2, now, now + 86400).unwrap();
    std::fs::write(format!("{dir}/crl-empty.pem"), pem_crl(&empty)).unwrap();
    std::fs::write(format!("{dir}/crl-revoked.pem"), pem_crl(&revoked)).unwrap();
    println!("written to {dir}");
    if a.get(2).map(String::as_str) == Some("serve") {
        let port = a.get(3).map(String::as_str).unwrap_or("8443");
        let l = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
        let cfg = ServerConfig { chain: vec![srv.der, ca.der.clone()], key: srv.key, alpn: vec![] };
        let roots = vec![Cert::parse(&ca.der).unwrap()];
        let lists = [Crl::parse(&empty).unwrap(), Crl::parse(&revoked).unwrap()];
        for (i, s) in l.incoming().take(2).enumerate() {
            match Tls::accept_asking(s.unwrap(), &cfg) {
                Ok(mut t) => {
                    let judged = if t.certificates.is_empty() { "no certificate".to_string() } else { format!("{:?}", check_client(&t.certificates, &roots, Some(&lists[i % 2]), now).map(|(c, _)| c.dns_names)) };
                    println!("connection {i}: {judged}");
                    let _ = t.write_all(format!("{judged}\n").as_bytes());
                    let mut b = [0u8; 1];
                    let _ = t.read(&mut b);
                }
                Err(e) => println!("connection {i}: {e}"),
            }
        }
    }
}
