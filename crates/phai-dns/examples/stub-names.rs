//! The stub resolver against real names, through this machine's own name servers
//! (`stub::system_servers`: /etc/resolv.conf, or Windows' network settings). One line per name.
//! `cargo run -p phai-dns --example stub-names [NAME...]`

use phai_dns::stub::{now, system_server_addrs, Stub};
use std::net::ToSocketAddrs;
use std::time::Instant;

const NAMES: &[&str] = &[
    "phai-erp.monrak.net",
    "www.thairath.co.th",
    "pantip.com",
    "www.sanook.com",
    "www.gov.go.th",
    "www.rd.go.th",
    "www.youtube.com",
    "shopee.co.th",
    "www.lazada.co.th",
    "line.me",
    "www.kasikornbank.com",
    "www.scb.co.th",
    "th.wikipedia.org",
    "www.google.com",
    "github.com",
    "www.cloudflare.com",
    "www.facebook.com",
    "no-such-name.phai.invalid",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = if args.is_empty() { NAMES.to_vec() } else { args.iter().map(String::as_str).collect() };
    let servers = system_server_addrs();
    println!("this machine's name servers: {servers:?}");
    let mut st = Stub::at(servers);
    let (mut agree, mut answered) = (0, 0);
    for name in &names {
        let t = Instant::now();
        let ours = st.lookup(name, now());
        let ms = t.elapsed().as_millis();
        // the OS's own answer, to compare: at least one address in common
        let os: Vec<std::net::IpAddr> = (*name, 443).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default();
        let same = match &ours {
            Ok(ips) => ips.iter().any(|ip| os.contains(ip)),
            Err(_) => os.is_empty(),
        };
        answered += ours.is_ok() as usize;
        agree += same as usize;
        match &ours {
            Ok(ips) => println!("{name}: {} addresses ({ms} ms), e.g. {:?}; the OS agrees: {same}", ips.len(), &ips[..ips.len().min(2)]),
            Err(e) => println!("{name}: {e} ({ms} ms); the OS agrees: {same}"),
        }
    }
    let t = Instant::now();
    for name in &names {
        let _ = st.lookup(name, now());
    }
    println!("names: {} asked, {answered} with addresses, the OS's resolver agrees on {agree}; all again from the cache in {} ms ({} answers kept)", names.len(), t.elapsed().as_millis(), st.kept());
}
