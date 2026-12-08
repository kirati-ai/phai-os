//! What Windows' Network does to find computers, for testing phai-smb's WS-Discovery without
//! Windows: a Probe for `wsdp:Device` to 239.255.255.250:3702 (sent twice, as SOAP-over-UDP repeats
//! it), every ProbeMatches heard for 3 s, then for each one the WS-Transfer Get posted to its
//! XAddrs and the computer's name read from the answer (`pub:Computer`).
//!
//!   wsd-probe [SECONDS]
//!   wsd-probe --listen SECONDS ADDRESS   the group joined on ADDRESS; each Hello and Bye heard

#[cfg(unix)]
fn main() {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--listen") {
        let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
        let on: Ipv4Addr = args.get(2).and_then(|s| s.parse().ok()).expect("--listen SECONDS ADDRESS");
        let s = UdpSocket::bind("0.0.0.0:3702").expect("UDP 3702");
        s.join_multicast_v4(&Ipv4Addr::new(239, 255, 255, 250), &on).expect("join the group");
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
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom");
    let id = phai_smb::wsd::urn(&b);
    let probe = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof"><soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action><wsa:MessageID>{id}</wsa:MessageID></soap:Header><soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body></soap:Envelope>"#
    );
    let s = UdpSocket::bind("0.0.0.0:0").expect("a UDP port");
    s.set_multicast_ttl_v4(1).ok();
    let to = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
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
        let Some(rest) = xaddrs.split_whitespace().next().and_then(|u| u.strip_prefix("http://")) else { continue };
        let (hostport, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
        let get = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"><soap:Header><wsa:To>{addr}</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action><wsa:MessageID>urn:uuid:00000000-0000-4000-8000-000000000001</wsa:MessageID><wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo></soap:Header><soap:Body/></soap:Envelope>"#
        );
        let mut c = match TcpStream::connect(hostport) {
            Ok(c) => c,
            Err(e) => {
                println!("{hostport}: {e}");
                continue;
            }
        };
        c.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let _ = write!(c, "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{get}", get.len());
        let mut r = String::new();
        let _ = c.read_to_string(&mut r);
        println!("Get {path}: {}", r.lines().next().unwrap_or(""));
        println!("  computer: {:?}", pick(&r, "Computer").unwrap_or_default());
        println!("  name: {:?}", pick(&r, "FriendlyName").unwrap_or_default());
        println!("  action: {:?}", pick(&r, "Action").unwrap_or_default());
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("wsd-probe runs on Linux");
}
