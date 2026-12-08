//! What Windows' Network does to find computers, for testing phai-smb's WS-Discovery without
//! Windows: a Probe for `wsdp:Device` to 239.255.255.250:3702 (sent twice, as SOAP-over-UDP repeats
//! it), every ProbeMatches heard for 3 s, then for each one the WS-Transfer Get posted to its
//! XAddrs and the computer's name read from the answer (`pub:Computer`).
//!
//! With an interface named, the same over IPv6: the Probe to [FF02::C] on that link, and every
//! address of XAddrs tried (a link-local one reached through that interface).
//!
//!   wsd-probe [SECONDS] [INTERFACE]
//!   wsd-probe --listen SECONDS ADDRESS|INTERFACE   the group joined on that IPv4 address, or
//!                                                  FF02::C on that interface; each Hello and Bye heard

#[cfg(unix)]
fn main() {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpStream, UdpSocket};
    use std::time::{Duration, Instant};

    let group6 = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xc);
    let index_of = |name: &str| -> u32 {
        std::fs::read_to_string(format!("/sys/class/net/{name}/ifindex"))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or_else(|| panic!("no interface {name}"))
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--listen") {
        let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
        let on = args.get(2).expect("--listen SECONDS ADDRESS|INTERFACE");
        let s = match on.parse::<Ipv4Addr>() {
            Ok(a) => {
                let s = UdpSocket::bind("0.0.0.0:3702").expect("UDP 3702");
                s.join_multicast_v4(&Ipv4Addr::new(239, 255, 255, 250), &a).expect("join the group");
                s
            }
            Err(_) => {
                let s = phai_discover::net::udp6(3702).expect("UDP [::]:3702, IPv6 only");
                s.join_multicast_v6(&group6, index_of(on)).expect("join FF02::C");
                s
            }
        };
        let until = Instant::now() + Duration::from_secs(secs);
        let mut buf = vec![0u8; 65536];
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok();
            let Ok((n, from)) = s.recv_from(&mut buf) else { break };
            let x = String::from_utf8_lossy(&buf[..n]);
            let action = x.split("Action>").nth(1).and_then(|a| a.split('<').next()).unwrap_or("?");
            let number = x.split("MessageNumber=\"").nth(1).and_then(|a| a.split('"').next()).unwrap_or("-");
            let xaddrs = x.split("XAddrs>").nth(1).and_then(|a| a.split('<').next()).unwrap_or("");
            println!("{from}: {} #{number} {xaddrs}", action.rsplit('/').next().unwrap_or(action));
        }
        return;
    }
    let secs: u64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(3);
    let link: Option<(String, u32)> = args.iter().find(|a| a.parse::<u64>().is_err()).map(|n| (n.clone(), index_of(n)));
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom");
    let id = phai_smb::wsd::urn(&b);
    let probe = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof"><soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action><wsa:MessageID>{id}</wsa:MessageID></soap:Header><soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body></soap:Envelope>"#
    );
    let (s, to): (UdpSocket, SocketAddr) = match &link {
        None => {
            let s = UdpSocket::bind("0.0.0.0:0").expect("a UDP port");
            s.set_multicast_ttl_v4(1).ok();
            (s, SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702).into())
        }
        Some((_, index)) => (UdpSocket::bind("[::]:0").expect("an IPv6 UDP port"), SocketAddrV6::new(group6, 3702, 0, *index).into()),
    };
    for _ in 0..2 {
        s.send_to(probe.as_bytes(), to).expect("send the Probe");
        std::thread::sleep(Duration::from_millis(100));
    }
    let until = Instant::now() + Duration::from_secs(secs);
    let mut buf = vec![0u8; 65536];
    let mut found: Vec<(String, String)> = Vec::new();
    let pick = |x: &str, tag: &str| -> Option<String> {
        let open = format!(":{tag}>");
        let i = x.find(&open)? + open.len();
        Some(x[i..i + x[i..].find('<')?].to_string())
    };
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok();
        let Ok((n, from)) = s.recv_from(&mut buf) else { break };
        let x = String::from_utf8_lossy(&buf[..n]).into_owned();
        if !x.contains("/discovery/ProbeMatches") || pick(&x, "RelatesTo").as_deref() != Some(id.as_str()) {
            continue;
        }
        let (addr, xaddrs) = (pick(&x, "Address").unwrap_or_default(), pick(&x, "XAddrs").unwrap_or_default());
        if found.iter().any(|f| f.0 == addr) {
            println!("again from {from} (the repeat)");
            continue;
        }
        println!("ProbeMatches from {from}: {addr}, types {:?}, XAddrs {xaddrs}", pick(&x, "Types").unwrap_or_default());
        found.push((addr, xaddrs));
    }
    if found.is_empty() {
        println!("no device answered in {secs} s");
        std::process::exit(1);
    }
    for (addr, xaddrs) in found {
        for uri in xaddrs.split_whitespace() {
            let Some(rest) = uri.strip_prefix("http://") else { continue };
            let (hostport, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
            // [IPv6]:port, a link-local one through the interface the Probe went out on
            let target: Option<SocketAddr> = match hostport.strip_prefix('[').and_then(|h| h.split_once("]:")) {
                Some((ip, port)) => {
                    let ip: Ipv6Addr = ip.parse().expect("an IPv6 address in XAddrs");
                    let scope = if ip.segments()[0] & 0xffc0 == 0xfe80 { link.as_ref().map(|l| l.1).unwrap_or(0) } else { 0 };
                    Some(SocketAddrV6::new(ip, port.parse().unwrap_or(80), 0, scope).into())
                }
                None => hostport.parse().ok().map(|a: SocketAddrV4| a.into()),
            };
            let Some(target) = target else { continue };
            let get = format!(
                r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"><soap:Header><wsa:To>{addr}</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action><wsa:MessageID>urn:uuid:00000000-0000-4000-8000-000000000001</wsa:MessageID><wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo></soap:Header><soap:Body/></soap:Envelope>"#
            );
            let mut c = match TcpStream::connect_timeout(&target, Duration::from_secs(5)) {
                Ok(c) => c,
                Err(e) => {
                    println!("{hostport}: {e}");
                    continue;
                }
            };
            c.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let _ = write!(
                c,
                "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{get}",
                get.len()
            );
            let mut r = String::new();
            let _ = c.read_to_string(&mut r);
            println!("Get {target}{path}: {}", r.lines().next().unwrap_or(""));
            println!("  computer: {:?}", pick(&r, "Computer").unwrap_or_default());
            println!("  name: {:?}", pick(&r, "FriendlyName").unwrap_or_default());
            println!("  action: {:?}", pick(&r, "Action").unwrap_or_default());
        }
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("wsd-probe runs on Linux");
}
