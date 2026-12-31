//! `phai-dhcp`: Phai's DHCP client (in place of dhcpcd).
//!
//!   phai-dhcp start IFACE   start keeping IFACE's address; returns when it has one (or after 15 s)
//!   phai-dhcp stop IFACE    give the address back and stop
//!   phai-dhcp keep IFACE    stop, keeping the address for good (a server turning DHCP on: phaid)
//!   phai-dhcp run IFACE     the same as start, in the foreground
//!   phai-dhcp status        each interface's lease
//!   phai-dhcp serve         Phai Server's DHCP role in the foreground (supervise-daemon runs it)
//!   phai-dhcp leases        the role's leases in use now
//!
//! ifupdown-ng calls start and stop through /usr/libexec/ifupdown-ng/phai-dhcp.

use std::process::ExitCode;

#[cfg(target_os = "linux")]
mod serve;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match (args.first().map(String::as_str), args.get(1)) {
        (Some("status"), _) => status(),
        #[cfg(target_os = "linux")]
        (Some("serve"), None) => serve::run(),
        #[cfg(target_os = "linux")]
        (Some("leases"), None) => serve::leases(),
        (Some(cmd @ ("start" | "stop" | "run" | "keep")), Some(iface)) if valid(iface) => linux::command(cmd, iface),
        _ => {
            eprintln!("usage: phai-dhcp start IFACE | stop IFACE | keep IFACE | run IFACE | status | serve | leases");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-dhcp: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Interface names as the kernel allows (at most 15 bytes, no '/'), so a name cannot reach
/// outside /run or /sys.
fn valid(iface: &str) -> bool {
    !iface.is_empty() && iface.len() <= 15 && iface.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && iface != "." && iface != ".."
}

fn status() -> Result<(), String> {
    let mut any = false;
    for e in std::fs::read_dir("/run").map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(iface) = name.strip_prefix("phai-dhcp.").and_then(|n| n.strip_suffix(".lease")) {
            any = true;
            println!("{iface}:");
            for l in std::fs::read_to_string(e.path()).unwrap_or_default().lines() {
                println!("  {l}");
            }
        }
    }
    if !any {
        println!("no lease");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
mod linux {
    pub fn command(_: &str, _: &str) -> Result<(), String> {
        Err("phai-dhcp runs on Linux".into())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use phai_dhcp::net::{self, Netlink};
    use phai_dhcp::{ip, netlink, Action, Client, Lease, Message};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    static STOP: AtomicBool = AtomicBool::new(false);
    /// Stop without giving the address back (SIGUSR1, from `keep`).
    static KEEP: AtomicBool = AtomicBool::new(false);

    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        fn kill(pid: i32, sig: i32) -> i32;
        fn setsid() -> i32;
    }
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    const SIGUSR1: i32 = 10;

    extern "C" fn on_keep(_: i32) {
        KEEP.store(true, Ordering::SeqCst);
        STOP.store(true, Ordering::SeqCst);
    }

    extern "C" fn on_signal(_: i32) {
        STOP.store(true, Ordering::SeqCst);
    }

    fn pid_file(iface: &str) -> String {
        format!("/run/phai-dhcp.{iface}.pid")
    }
    fn lease_run(iface: &str) -> String {
        format!("/run/phai-dhcp.{iface}.lease")
    }
    /// Kept across reboots on an installed disk, so INIT-REBOOT asks for the same address.
    fn lease_kept(iface: &str) -> String {
        format!("/var/lib/phai-dhcp/{iface}.lease")
    }

    fn unix_now() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
    }

    fn running(iface: &str) -> Option<i32> {
        let pid: i32 = std::fs::read_to_string(pid_file(iface)).ok()?.trim().parse().ok()?;
        std::path::Path::new(&format!("/proc/{pid}")).exists().then_some(pid)
    }

    pub fn command(cmd: &str, iface: &str) -> Result<(), String> {
        match cmd {
            "run" => run(iface),
            "keep" => keep(iface),
            "stop" => {
                let Some(pid) = running(iface) else { return Ok(()) };
                // SAFETY: kill(2) with a pid read from our own pid file.
                unsafe { kill(pid, SIGTERM) };
                for _ in 0..50 {
                    if running(iface).is_none() {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(format!("{iface}: phai-dhcp {pid} did not stop in 5 s"))
            }
            _ => {
                if let Some(l) = net::fixed(iface) {
                    return set_fixed(iface, &l);
                }
                if running(iface).is_some() {
                    return Ok(());
                }
                let _ = std::fs::remove_file(lease_run(iface));
                let me = std::env::current_exe().map_err(|e| e.to_string())?;
                let log = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/var/log/phai-dhcp.log")
                    .map_err(|e| e.to_string())?;
                use std::os::unix::process::CommandExt;
                let mut c = std::process::Command::new(me);
                c.args(["run", iface])
                    .stdin(std::process::Stdio::null())
                    .stdout(log.try_clone().map_err(|e| e.to_string())?)
                    .stderr(log);
                // SAFETY: setsid(2) only, in the child before exec: it leaves ifupdown's session.
                unsafe {
                    c.pre_exec(|| {
                        setsid();
                        Ok(())
                    });
                }
                c.spawn().map_err(|e| e.to_string())?;
                // As dhcpcd does by default: wait a while for an address, then leave it working on. With no
                // cable in (or no network joined) none can come: 4 s for the link to come up, no more, or the
                // boot's bar stood at the network for all 15 (a Server on a laptop with no cable, 2026-12-19).
                // A Desktop waits 1 s: nothing of its start needs the address, and a laptop on Wi-Fi alone
                // stood here for 5 of its 11 seconds (the Dell, 2026-12-27)
                let most = phai_dhcp::grace(&std::fs::read_to_string("/etc/phai-release").unwrap_or_default());
                let mut linked = false;
                for n in 0..150 {
                    linked |= net::carrier(iface);
                    if n >= most && !linked {
                        println!("phai-dhcp: {iface}: no cable or network yet; waiting for it in the background");
                        return Ok(());
                    }
                    if std::path::Path::new(&lease_run(iface)).exists() {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                eprintln!("phai-dhcp: {iface}: no address yet; still asking in the background");
                Ok(())
            }
        }
    }

    /// `start` on a card /etc/network/interfaces gives a fixed address (a Wi-Fi card, whose setting ifupdown does not
    /// put on at boot): the address, the way out and the name servers, and no client. Done again, it changes nothing.
    /// phai-wifi's watcher reads the note it leaves in /run and does it again for a card pulled out and put in.
    fn set_fixed(iface: &str, l: &Lease) -> Result<(), String> {
        let index = net::index(iface).map_err(|e| format!("{iface}: {e}"))?;
        let mut nl = Netlink::open().map_err(|e| format!("netlink: {e}"))?;
        nl.ask(|s| netlink::link_up(s, index)).map_err(|e| format!("{iface} up: {e}"))?;
        net::configure(&mut nl, index, net::rank(iface), l, u32::MAX).map_err(|e| format!("{iface}: {e}"))?;
        net::resolv_again().map_err(|e| format!("resolv.conf: {e}"))?;
        let _ = std::fs::write(phai_sys::ifaces::fixed_note(iface), phai_sys::ifaces::note_of(index, l.addr, l.prefix));
        Ok(())
    }

    /// The client stopped without a RELEASE, and its address and routes put back with no end:
    /// what a server needs when it starts giving addresses itself (a DHCP server keeps its address,
    /// RFC 2131 1.4's servers are configured by hand). phaid writes the same address into
    /// /etc/network/interfaces first, for the next boot.
    fn keep(iface: &str) -> Result<(), String> {
        let text = std::fs::read_to_string(lease_run(iface)).map_err(|e| format!("{iface}: no lease to keep ({e})"))?;
        let lease = Lease::from_text(&text, 0.0, unix_now()).ok_or(format!("{iface}: the lease does not read"))?;
        if let Some(pid) = running(iface) {
            // SAFETY: kill(2) with a pid read from our own pid file.
            unsafe { kill(pid, SIGUSR1) };
            let mut gone = false;
            for _ in 0..50 {
                if running(iface).is_none() {
                    gone = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if !gone {
                return Err(format!("{iface}: phai-dhcp {pid} did not stop in 5 s"));
            }
        }
        // an older client dies on SIGUSR1 without tidying up: its pid file goes here
        let _ = std::fs::remove_file(pid_file(iface));
        let index = net::index(iface).map_err(|e| format!("{iface}: {e}"))?;
        let mut nl = Netlink::open().map_err(|e| format!("netlink: {e}"))?;
        net::configure(&mut nl, index, net::rank(iface), &lease, u32::MAX).map_err(|e| format!("{iface}: {e}"))?;
        let _ = std::fs::remove_file(lease_run(iface));
        let _ = std::fs::remove_file(lease_kept(iface));
        log(iface, &format!("{}/{} kept for good", lease.addr, lease.prefix));
        Ok(())
    }

    fn log(iface: &str, s: &str) {
        eprintln!("{} {iface}: {s}", chrono_now());
    }

    fn chrono_now() -> String {
        phai_dhcp::stamp(unix_now() as u64)
    }

    fn run(iface: &str) -> Result<(), String> {
        let index = net::index(iface).map_err(|e| format!("{iface}: {e}"))?;
        let mac = net::mac(iface).map_err(|e| format!("{iface}: {e}"))?;
        std::fs::write(pid_file(iface), format!("{}\n", std::process::id())).map_err(|e| e.to_string())?;
        // SAFETY: the handler only stores to an atomic.
        unsafe {
            signal(SIGTERM, on_signal);
            signal(SIGINT, on_signal);
            signal(SIGUSR1, on_keep);
        }
        let mut nl = Netlink::open().map_err(|e| format!("netlink: {e}"))?;
        nl.ask(|s| netlink::link_up(s, index)).map_err(|e| format!("{iface} up: {e}"))?;
        let sock = net::dhcp_socket(iface).map_err(|e| format!("{iface} port 68: {e}"))?;
        let raw = net::Packet::sender(index, net::ETH_P_IP).map_err(|e| format!("{iface} packet socket: {e}"))?;
        // Hears every IPv4 packet that comes, so it is there only while an answer is awaited: with a lease held and nothing asked, a
        // film coming over the network woke this client for each of its packets (a sixth of a processor on the Dell, 2026-12-29).
        let mut ears: Option<net::Packet> = None;
        let _ = sock.set_nonblocking(true);

        let begun = Instant::now();
        let now = || begun.elapsed().as_secs_f64();
        let hostname = std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty());
        let mut seed = [0u8; 8];
        let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed));
        let mut client = Client::new(mac, hostname, u64::from_ne_bytes(seed));
        if let Some(l) = std::fs::read_to_string(lease_kept(iface)).ok().and_then(|t| Lease::from_text(&t, now(), unix_now())) {
            if l.expires() > now() {
                log(iface, &format!("asking again for {}", l.addr));
                client = client.with_lease(l);
            }
        }

        let mut link = net::carrier(iface);
        let mut buf = vec![0u8; 1500];
        let mut actions = Vec::new();
        loop {
            if STOP.load(Ordering::SeqCst) {
                if KEEP.load(Ordering::SeqCst) {
                    let _ = std::fs::remove_file(pid_file(iface));
                    log(iface, "stopped; the address stays for good");
                    return Ok(());
                }
                let acts = client.release(now());
                do_actions(iface, index, (&sock, &raw), &mut nl, acts, now());
                let _ = std::fs::remove_file(pid_file(iface));
                let _ = std::fs::remove_file(lease_run(iface));
                log(iface, "stopped");
                return Ok(());
            }
            // The card was pulled out (a phone or an adapter on USB), or another has its name now: this client has
            // nothing left to do. The kernel took the address and the routes with the card; the watcher (phai-wifi)
            // begins a new client for the next one.
            if net::index(iface).ok() != Some(index) {
                let _ = std::fs::remove_file(lease_run(iface));
                if let Err(e) = net::forget_resolv(iface) {
                    log(iface, &format!("resolv.conf: {e}"));
                }
                let _ = std::fs::remove_file(pid_file(iface));
                log(iface, "the card is gone; ended");
                return Ok(());
            }
            let up = net::carrier(iface);
            if up && !link {
                log(iface, "link up");
                actions.extend(client.link_up(now()));
            } else if !up && link {
                log(iface, "link down");
            }
            link = up;
            if up && now() >= client.next() {
                actions.extend(client.timer(now()));
            }
            if client.awaits() {
                if ears.is_none() {
                    ears = Some(net::Packet::open(index).map_err(|e| format!("{iface} packet socket: {e}"))?);
                }
            } else {
                ears = None;
            }
            do_actions(iface, index, (&sock, &raw), &mut nl, std::mem::take(&mut actions), now());

            // Everything for port 68 is heard on the packet socket; the UDP socket only sends unicast,
            // so what queues on it is dropped.
            while sock.recv_from(&mut buf).is_ok() {}
            let wait = (client.next() - now()).clamp(0.05, 1.0);
            let Some(ears) = &ears else {
                std::thread::sleep(Duration::from_secs_f64(wait));
                continue;
            };
            if let Some(n) = ears.recv(&mut buf, Duration::from_secs_f64(wait)) {
                if let Some((_, phai_dhcp::CLIENT_PORT, payload)) = ip::parse_udp(&buf[..n]) {
                    if let Ok(m) = Message::parse(payload) {
                        actions.extend(client.receive(&m, now()));
                    }
                }
            }
        }
    }

    fn do_actions(iface: &str, index: u32, (sock, raw): (&std::net::UdpSocket, &net::Packet), nl: &mut Netlink, acts: Vec<Action>, now: f64) {
        for a in acts {
            match a {
                Action::Send(m, to) => {
                    // Broadcasts go out whole from the packet socket (from ciaddr, or 0.0.0.0 with none
                    // yet), so they leave even with no address or route; unicast (RENEWING) by UDP.
                    let r = match to {
                        None => raw.broadcast(&ip::udp_packet(m.ciaddr, std::net::Ipv4Addr::BROADCAST, phai_dhcp::CLIENT_PORT, phai_dhcp::SERVER_PORT, &m.to_bytes())),
                        Some(_) => net::send_to(sock, &m.to_bytes(), to),
                    };
                    if let Err(e) = r {
                        log(iface, &format!("send: {e}"));
                    }
                }
                Action::Configure(l) => {
                    let l = if net::on_usb(iface) {
                        let Some(l) = l.from_usb() else {
                            log(iface, "the subnet it gives is wider than a network on USB may have; not taken");
                            continue;
                        };
                        l
                    } else {
                        l
                    };
                    let valid = if l.time == u32::MAX { u32::MAX } else { (l.expires() - now).max(1.0) as u32 };
                    match net::configure(nl, index, net::rank(iface), &l, valid) {
                        Ok(()) => {
                            log(iface, &format!("{}/{} from {}, {} s", l.addr, l.prefix, l.server, l.time));
                            if let Err(e) = net::write_resolv(iface, &l) {
                                log(iface, &format!("resolv.conf: {e}"));
                            }
                            let text = l.to_text(now, unix_now());
                            let _ = std::fs::write(format!("{}.new", lease_run(iface)), &text);
                            let _ = std::fs::rename(format!("{}.new", lease_run(iface)), lease_run(iface));
                            let _ = std::fs::create_dir_all("/var/lib/phai-dhcp");
                            let _ = std::fs::write(lease_kept(iface), &text);
                        }
                        Err(e) => log(iface, &format!("setting {}: {e}", l.addr)),
                    }
                }
                Action::Deconfigure(l) => {
                    net::deconfigure(nl, index, net::rank(iface), &l);
                    let _ = std::fs::remove_file(lease_run(iface));
                    if let Err(e) = net::forget_resolv(iface) {
                        log(iface, &format!("resolv.conf: {e}"));
                    }
                    log(iface, &format!("{} taken off", l.addr));
                }
            }
        }
    }
}

