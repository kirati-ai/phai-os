//! Asks the LAN one mDNS question and prints every answer heard for 2 s: for testing phaid's
//! responder from another machine over IPv4 or IPv6, without Avahi or Bonjour.
//!
//!   mdns-ask NAME TYPE                     over IPv4, from a port of its own (a legacy query, RFC
//!                                          6762 6.7: answered straight back)
//!   mdns-ask NAME TYPE INTERFACE           over IPv6 on that interface, the same way
//!   mdns-ask NAME TYPE INTERFACE --group   over IPv6 from port 5353 with the group joined, so the
//!                                          answer comes as a multicast to FF02::FB (RFC 6762 6)
//!
//! TYPE is A, AAAA, PTR, SRV, TXT or ANY.

#[cfg(unix)]
fn main() {
    use phai_discover::dns::{self, Data};
    use phai_discover::{query, GROUP, GROUP6, PORT};
    use std::net::{SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(name), Some(kind)) = (args.first(), args.get(1)) else {
        eprintln!("usage: mdns-ask NAME TYPE [INTERFACE [--group]]");
        std::process::exit(2);
    };
    let qtype = match kind.to_ascii_uppercase().as_str() {
        "A" => dns::TYPE_A,
        "AAAA" => dns::TYPE_AAAA,
        "PTR" => dns::TYPE_PTR,
        "SRV" => dns::TYPE_SRV,
        "TXT" => dns::TYPE_TXT,
        "ANY" => dns::TYPE_ANY,
        other => panic!("no type {other}"),
    };
    let link = args.get(2).filter(|a| !a.starts_with("--"));
    let group = args.iter().any(|a| a == "--group");
    let (s, to): (UdpSocket, SocketAddr) = match link {
        None => (UdpSocket::bind("0.0.0.0:0").expect("a UDP port"), SocketAddrV4::new(GROUP, PORT).into()),
        Some(l) => {
            let index: u32 = std::fs::read_to_string(format!("/sys/class/net/{l}/ifindex")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or_else(|| panic!("no interface {l}"));
            let s = if group {
                let s = phai_discover::net::udp6(PORT).expect("UDP [::]:5353");
                s.join_multicast_v6(&GROUP6, index).expect("join FF02::FB");
                s
            } else {
                UdpSocket::bind("[::]:0").expect("an IPv6 UDP port")
            };
            (s, SocketAddrV6::new(GROUP6, PORT, 0, index).into())
        }
    };
    let mut q = query(name, qtype);
    q.id = if group { 0 } else { std::process::id() as u16 };
    s.send_to(&q.to_bytes(), to).expect("send the question");
    let until = Instant::now() + Duration::from_secs(2);
    let mut buf = vec![0u8; 9000];
    let mut heard = 0;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok();
        let Ok((n, from)) = s.recv_from(&mut buf) else { break };
        let Ok(m) = dns::parse(&buf[..n]) else { continue };
        if !m.is_response() || m.answers.is_empty() {
            continue;
        }
        heard += 1;
        println!("from {from} (id {}, {} answers, {} additional):", m.id, m.answers.len(), m.additional.len());
        for (section, r) in m.answers.iter().map(|r| ("answer", r)).chain(m.additional.iter().map(|r| ("additional", r))) {
            let data = match &r.data {
                Data::A(a) => format!("A {a}"),
                Data::Aaaa(a) => format!("AAAA {a}"),
                Data::Ptr(p) => format!("PTR {}", p.to_text()),
                Data::Cname(c) => format!("CNAME {}", c.to_text()),
                Data::Mx { preference, exchange } => format!("MX {preference} {}", exchange.to_text()),
                Data::Srv { port, target, .. } => format!("SRV {}:{port}", target.to_text()),
                Data::Txt(t) => format!("TXT {:?}", t.iter().map(|x| String::from_utf8_lossy(x).into_owned()).collect::<Vec<_>>()),
                Data::Other(t, b) => format!("type {t}, {} bytes", b.len()),
            };
            println!("  {section:10} {} ttl {} {data}", r.name.to_text(), r.ttl);
        }
    }
    if heard == 0 {
        println!("no answer in 2 s");
        std::process::exit(1);
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("mdns-ask runs on Linux");
}
