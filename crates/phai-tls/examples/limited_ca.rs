//! บร1's reference check: an office's limited authority and certificates inside and outside its
//! names, written as PEM to a folder, for OpenSSL (`openssl verify`) and Windows (CryptoAPI's chain)
//! to judge as phai-tls does. `cargo run -p phai-tls --example limited_ca -- DIR`
use phai_tls::x509::{key_from, make_ca_limited, make_server, pem, Limits};
use std::net::IpAddr;

fn main() {
    let dir = std::env::args().nth(1).expect("a folder");
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let key = key_from([5; 32]);
    let cn = "Phai Server CA phai-srv";
    let ca = make_ca_limited(cn, key, [3; 16], now, Some(&Limits::office("office.example", "phai-srv"))).unwrap();
    std::fs::write(format!("{dir}/ca.pem"), pem(&ca.der)).unwrap();
    let leaves: [(&str, &[&str], &[&str]); 4] = [
        ("inside", &["phai-srv.local", "mail.office.example"], &["192.168.1.10"]),
        ("outside-name", &["www.google.com"], &[]),
        ("outside-ip", &["phai-srv.local"], &["8.8.8.8"]),
        ("mixed", &["phai-srv.local", "ktb.co.th"], &[]),
    ];
    for (i, (name, dns, ips)) in leaves.iter().enumerate() {
        let dns: Vec<String> = dns.iter().map(|s| s.to_string()).collect();
        let ips: Vec<IpAddr> = ips.iter().map(|s| s.parse().unwrap()).collect();
        let made = make_server(cn, &key, key_from([10 + i as u8; 32]), &dns, &ips, [20 + i as u8; 16], now).unwrap();
        std::fs::write(format!("{dir}/{name}.pem"), pem(&made.der)).unwrap();
    }
    println!("written to {dir}");
}
