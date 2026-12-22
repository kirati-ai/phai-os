//! `phai-fw`: Phai's firewall (in place of `nft -f /etc/nftables.nft`).
//!
//!   phai-fw apply [--conf FILE]   put the rules in place: Alpine's base, then the ports in the file
//!                                 (an `on SERVICE` port only while SERVICE is linked in a runlevel)
//!   phai-fw refresh [SERVICE]     `apply` again, only when phai-fw itself is turned on (linked in a
//!                                 runlevel) and, with SERVICE, only when a port is `on SERVICE`:
//!                                 what rc-update and a service's start run, never turning on a
//!                                 firewall its admin turned off
//!   phai-fw off                   take Phai's rules away (nothing filtered): the one way to do it,
//!                                 stopping the service leaves them
//!   phai-fw close                 every port closed, unless rules that keep people out are there
//!                                 already (phai-init, when `apply` could not be run at the boot)
//!   phai-fw status [--conf FILE]  what the kernel holds now, beside the file: 0 the file's rules,
//!                                 1 rules there but not the file's, 3 none, 4 it cannot be asked
//!
//! `apply` fails closed: when the file cannot be read or the kernel refuses its rules, the rules
//! already there stay; with none there (at boot), Alpine's base goes in with no port open. Either
//! way it says so and ends with an error.
//!   phai-fw show [--conf FILE]    print the rules that `apply` would put in place
//!   phai-fw scan HOST [--udp] [FIRST-LAST]   what another machine sees: open, closed, filtered

#[cfg(target_os = "linux")]
use phai_fw::phai_kernel;
use phai_fw::{conf, Ruleset};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let conf_path = args.iter().position(|a| a == "--conf").and_then(|i| args.get(i + 1)).cloned();
    let r = match args.first().map(String::as_str) {
        Some("show") => ruleset(conf_path).map(|(rs, shut)| {
            print!("{}", rs.describe());
            for p in shut {
                println!("# closed now: {} {} (on {}, not turned on)", if p.proto == phai_fw::TCP { "tcp" } else { "udp" }, p.port, p.service.unwrap_or_default());
            }
        }),
        Some("apply") => ruleset(conf_path).and_then(|(rs, _)| apply(&rs)).map_err(closed),
        Some("refresh") => refresh(args.get(1).filter(|a| !a.starts_with("--")).map(String::as_str), conf_path),
        Some("off") => off().map(|_| println!("phai-fw: Phai's rules are out of the kernel, nothing is filtered; phai-fw apply puts them back")),
        Some("close") => close().map(|said| println!("phai-fw: {said}")),
        Some("status") => return status(conf_path),
        Some("scan") if args.len() > 1 => scan(&args[1], args.iter().any(|a| a == "--udp"), args.iter().skip(2).find(|a| a.contains('-') && !a.starts_with("--"))),
        _ => {
            eprintln!("usage: phai-fw apply [--conf FILE] | refresh [SERVICE] | off | close | status [--conf FILE] | show [--conf FILE] | scan HOST [--udp] [FIRST-LAST]");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-fw: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: Option<String>) -> Result<(Vec<phai_fw::Port>, conf::Links), String> {
    let path = path.unwrap_or_else(|| conf::PATH.to_string());
    Ok(match std::fs::read_to_string(&path) {
        Ok(t) => (conf::parse(&t).map_err(|e| format!("{path}: {e}"))?, conf::links(&t).map_err(|e| format!("{path}: {e}"))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (conf::default_ports(), conf::Links::default()),
        // there and not readable: not the default's open ports in its place
        Err(e) => return Err(format!("{path}: {e}")),
    })
}

/// The rules for the ports open now, and the `on` ports left closed (their service is off).
fn ruleset(path: Option<String>) -> Result<(Ruleset, Vec<phai_fw::Port>), String> {
    let (ports, links) = read(path)?;
    let on = |s: &str| conf::linked_under(std::path::Path::new(conf::RUNLEVELS), s);
    let open = conf::open_now(&ports, on);
    let shut = ports.into_iter().filter(|p| !open.contains(p)).collect();
    Ok((Ruleset::with_links(&open, &links), shut))
}

fn refresh(service: Option<&str>, path: Option<String>) -> Result<(), String> {
    let (ports, _) = read(path.clone())?;
    if !conf::refresh_wanted(&ports, service, |s| conf::linked_under(std::path::Path::new(conf::RUNLEVELS), s)) {
        return Ok(());
    }
    ruleset(path).and_then(|(rs, _)| apply(&rs))
}

/// Whether the rules go to Phai's own kernel (and not to Linux's nf_tables).
#[cfg(target_os = "linux")]
fn on_phai() -> Result<bool, String> {
    phai_kernel::here().map_err(|e| format!("{}: {e}", phai_kernel::DOOR))
}

#[cfg(target_os = "linux")]
fn apply(rs: &Ruleset) -> Result<(), String> {
    if on_phai()? {
        phai_kernel::send(&phai_kernel::set(rs)?).map_err(|e| format!("Phai's kernel refused the rules: {e}"))?;
        println!("phai-fw: {} rules in Phai's kernel", rs.len());
        return Ok(());
    }
    let (batch, seqs) = phai_fw::nft::apply(rs, 1);
    phai_fw::net::send_batch(&batch, &seqs).map_err(|e| format!("the kernel refused the rules: {e}"))?;
    println!("phai-fw: {} rules in table inet {}", rs.len(), rs.table);
    Ok(())
}

/// The rules could not be put in place: what was there stays; with nothing there, no port is open.
#[cfg(target_os = "linux")]
fn closed(why: String) -> String {
    match close() {
        Ok(said) => format!("{why}; {said}"),
        Err(e) => format!("{why}; no rules are there, and closing every port failed too: {e}"),
    }
}

#[cfg(target_os = "linux")]
fn close() -> Result<&'static str, String> {
    let there = if on_phai()? {
        phai_kernel::counters().is_ok_and(|c| phai_kernel::keeps_out(&c))
    } else {
        phai_fw::net::table("phai").is_ok_and(|t| phai_fw::seen::open(&t).is_none())
    };
    if there {
        return Ok("the rules from before stay");
    }
    apply(&Ruleset::new(&[])).map(|_| "no rules were there, so every port is closed until phai-fw apply works")
}

#[cfg(target_os = "linux")]
fn status(path: Option<String>) -> ExitCode {
    use phai_fw::seen::{open, standing, Standing};
    let phai = on_phai();
    let asked = match &phai {
        Ok(true) => phai_kernel::counters().map(|c| match ruleset(path) {
            Ok((rs, _)) => phai_kernel::standing(&c, &rs),
            Err(e) if phai_kernel::keeps_out(&c) => Standing::Differs(e),
            Err(_) => phai_kernel::standing(&c, &Ruleset::new(&[])),
        }),
        Ok(false) => phai_fw::net::table("phai").map(|t| match ruleset(path) {
            Ok((rs, _)) => standing(&t, &rs),
            Err(e) => open(&t).map(Standing::NotThere).unwrap_or(Standing::Differs(e)),
        }),
        Err(e) => Err(std::io::Error::other(e.clone())),
    };
    let s = match asked {
        Ok(s) => s,
        Err(e) => {
            eprintln!("phai-fw: cannot ask the kernel for its rules: {e}");
            return ExitCode::from(4);
        }
    };
    match s {
        Standing::AsConf(n) => {
            println!("phai-fw: in place: {n} rules in the kernel, as firewall.conf says");
            ExitCode::SUCCESS
        }
        Standing::Differs(why) => {
            println!("phai-fw: in place, but not as firewall.conf says: {why}");
            ExitCode::from(1)
        }
        Standing::NotThere(why) => {
            println!("phai-fw: NOT in place, nothing is filtered: {why}; phai-fw apply puts it back");
            ExitCode::from(3)
        }
    }
}

#[cfg(target_os = "linux")]
fn off() -> Result<(), String> {
    if on_phai()? {
        return phai_kernel::send(&phai_kernel::open()).map_err(|e| e.to_string());
    }
    let (batch, seqs) = phai_fw::nft::remove("phai", 1);
    phai_fw::net::send_batch(&batch, &seqs).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "linux"))]
fn apply(_: &Ruleset) -> Result<(), String> {
    Err("the rules go to Linux's kernel; `show` and `scan` work here".into())
}

#[cfg(not(target_os = "linux"))]
fn closed(why: String) -> String {
    why
}

#[cfg(not(target_os = "linux"))]
fn close() -> Result<&'static str, String> {
    apply(&Ruleset::new(&[])).map(|_| "")
}

#[cfg(not(target_os = "linux"))]
fn status(_: Option<String>) -> ExitCode {
    eprintln!("phai-fw: the rules are in Linux's kernel");
    ExitCode::from(4)
}

#[cfg(not(target_os = "linux"))]
fn off() -> Result<(), String> {
    apply(&Ruleset::new(&[]))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    Open,
    Closed,
    Filtered,
}

/// A connect scan from this machine: TCP open (connected), closed (refused: a RST or a reject),
/// filtered (no answer in 400 ms). With --udp: closed when an ICMP port-unreachable comes back,
/// otherwise open-or-filtered (UDP cannot tell those apart without an answer).
fn scan(host: &str, udp: bool, range: Option<&String>) -> Result<(), String> {
    let ip: IpAddr = (host, 0).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?.ip();
    let (first, last) = match range {
        Some(r) => {
            let (a, b) = r.split_once('-').ok_or("FIRST-LAST")?;
            (a.parse::<u16>().map_err(|e| e.to_string())?, b.parse::<u16>().map_err(|e| e.to_string())?)
        }
        None => (1, 65535),
    };
    let next = AtomicUsize::new(first as usize);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..256 {
            s.spawn(|| loop {
                let p = next.fetch_add(1, Ordering::Relaxed);
                if p > last as usize {
                    break;
                }
                let addr = SocketAddr::new(ip, p as u16);
                let seen = if udp { probe_udp(addr) } else { probe_tcp(addr) };
                found.lock().unwrap().push((p as u16, seen));
            });
        }
    });
    let mut f = found.into_inner().unwrap();
    f.sort();
    let count = |k: Seen| f.iter().filter(|(_, s)| *s == k).count();
    let list = |k: Seen| f.iter().filter(|(_, s)| *s == k).map(|(p, _)| p.to_string()).collect::<Vec<_>>().join(" ");
    let proto = if udp { "udp" } else { "tcp" };
    let (o, c, x) = if udp { ("open|filtered", "closed", "-") } else { ("open", "closed", "filtered") };
    println!("{proto} {ip} ports {first}-{last}");
    if udp {
        println!("{c}: {} [{}]", count(Seen::Closed), list(Seen::Closed));
        println!("{o}: {}", count(Seen::Filtered) + count(Seen::Open));
    } else {
        println!("{o}: {} [{}]", count(Seen::Open), list(Seen::Open));
        println!("{c}: {} [{}]", count(Seen::Closed), list(Seen::Closed));
        println!("{x}: {}", count(Seen::Filtered));
    }
    Ok(())
}

fn probe_tcp(a: SocketAddr) -> Seen {
    match TcpStream::connect_timeout(&a, Duration::from_millis(400)) {
        Ok(_) => Seen::Open,
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => Seen::Closed,
        Err(_) => Seen::Filtered,
    }
}

fn probe_udp(a: SocketAddr) -> Seen {
    let bind = if a.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let Ok(s) = UdpSocket::bind(bind) else { return Seen::Filtered };
    if s.connect(a).is_err() {
        return Seen::Filtered;
    }
    let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
    let mut buf = [0u8; 64];
    for _ in 0..2 {
        let _ = s.send(b"phai-fw");
        match s.recv(&mut buf) {
            Ok(_) => return Seen::Open,
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Seen::Closed,
            Err(_) => {}
        }
    }
    Seen::Filtered
}
