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
//!                                 1 rules there but not the file's, 3 none, 4 it cannot be asked,
//!                                 5 there is no file, and every port is closed
//!   phai-fw renew                 after an update brought another phai-fw (phai-update runs it): the file's
//!                                 rules put in again by this one, when the firewall is on and the file
//!                                 is whole; else what is there stays, and that is said
//!   phai-fw restore               write the firewall.conf this machine's edition comes with (a
//!                                 Desktop's: every port closed), only where there is none, and put it in place
//!
//! `apply` fails closed: when the file cannot be read or the kernel refuses its rules, the rules
//! already there stay; with none there (at boot), Alpine's base goes in with no port open. With no
//! file at all every port is closed, whatever was there. Either way it says so and ends with an error.
//!   phai-fw show [--conf FILE]    print the rules that `apply` would put in place
//!   phai-fw scan HOST [--udp] [FIRST-LAST]   what another machine sees: open, closed, filtered

#[cfg(target_os = "linux")]
use phai_fw::phai_kernel;
use phai_fw::{conf, file, Ruleset};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let conf_path = args.iter().position(|a| a == "--conf").and_then(|i| args.get(i + 1)).cloned();
    let r = match args.first().map(String::as_str) {
        Some("show") => ruleset(conf_path).map(|s| {
            print!("{}", s.rules.describe());
            if let Some(why) = s.wrong {
                println!("# {why}");
            }
            for p in s.shut {
                println!("# closed now: {} {} (on {}, not turned on)", if p.proto == phai_fw::TCP { "tcp" } else { "udp" }, p.port, p.service.unwrap_or_default());
            }
        }),
        Some("apply") => apply_file(conf_path),
        Some("renew") => renew(conf_path).map(|said| println!("phai-fw: {said}")),
        Some("restore") => {
            let (edition, text) = conf::default_for(&std::fs::read_to_string("/etc/phai-release").unwrap_or_default());
            file::File::default().restore(text).and_then(|()| {
                println!("phai-fw: {} is back as {edition} comes with it", conf::PATH);
                apply_file(None)
            })
        }
        Some("refresh") => refresh(args.get(1).filter(|a| !a.starts_with("--")).map(String::as_str), conf_path),
        Some("off") => off().map(|_| println!("phai-fw: Phai's rules are out of the kernel, nothing is filtered; phai-fw apply puts them back")),
        Some("close") => close().map(|said| println!("phai-fw: {said}")),
        Some("status") => return status(conf_path),
        Some("scan") if args.len() > 1 => scan(&args[1], args.iter().any(|a| a == "--udp"), args.iter().skip(2).find(|a| a.contains('-') && !a.starts_with("--"))),
        _ => {
            eprintln!("usage: phai-fw apply [--conf FILE] | refresh [SERVICE] | off | close | status [--conf FILE] | renew | restore | show [--conf FILE] | scan HOST [--udp] [FIRST-LAST]");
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

/// The file; None when firewall.conf itself is gone, or empty. A FILE that was named and is not there is a mistake, not that.
fn read(path: Option<String>) -> Result<Option<conf::Conf>, String> {
    let named = path.is_some();
    let path = path.unwrap_or_else(|| conf::PATH.to_string());
    match std::fs::read(&path) {
        // a file of no bytes is what a full disk or a power cut leaves, not a keeper's choice
        Ok(b) if b.is_empty() && !named => Ok(None),
        Ok(b) => conf::read_bytes(&b).map(Some).map_err(|e| format!("{path}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !named => Ok(None),
        // there and not readable
        Err(e) => Err(format!("{path}: {e}")),
    }
}

/// What the file asks for now.
struct Set {
    rules: Ruleset,
    /// The `on` ports left closed (their service is off).
    shut: Vec<phai_fw::Port>,
    /// What of the file is not in the rules: its last line cut short, or all of it.
    wrong: Option<String>,
}

fn ruleset(path: Option<String>) -> Result<Set, String> {
    let c = read(path)?.unwrap_or_else(|| conf::Conf { unfinished: Some(file::GONE.into()), ..Default::default() });
    let on = |s: &str| conf::linked_under(std::path::Path::new(conf::RUNLEVELS), s);
    let open = conf::open_now(&c.ports, on);
    let shut = c.ports.into_iter().filter(|p| !open.contains(p)).collect();
    Ok(Set { rules: Ruleset::with_links(&open, &c.links), shut, wrong: c.unfinished })
}

/// The file's rules put in the kernel. Err too when they are in place and the file is not whole, or not there.
fn apply_file(path: Option<String>) -> Result<(), String> {
    // two at once would else leave the older file's rules; where there is no lock to be had, the rules matter more
    let held = file::hold(std::path::Path::new(file::LOCK));
    if let Err(e) = &held {
        eprintln!("phai-fw: {}: {e}; going on without it", file::LOCK);
    }
    let s = ruleset(path).map_err(closed)?;
    apply(&s.rules).map_err(closed)?;
    s.wrong.map_or(Ok(()), Err)
}

fn refresh(service: Option<&str>, path: Option<String>) -> Result<(), String> {
    let ports = read(path.clone())?.map(|c| c.ports).unwrap_or_default();
    if !conf::refresh_wanted(&ports, service, |s| conf::linked_under(std::path::Path::new(conf::RUNLEVELS), s)) {
        return Ok(());
    }
    apply_file(path)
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
    use phai_fw::net::{send_batch, table, Failed};
    use phai_fw::seen::{standing, Standing};
    let (batch, ack) = phai_fw::nft::apply(rs, 1);
    match send_batch(&batch, ack) {
        Ok(()) => {}
        Err(Failed::Refused(e)) => return Err(format!("the kernel refused the rules: {e}")),
        // the kernel's own word lost on the way: what it holds says whether it took them
        Err(Failed::Unsure(e)) => match table(&rs.table).map(|t| standing(&t, rs)) {
            Ok(Standing::AsConf(_)) => {}
            Ok(_) => return Err(format!("the kernel did not take the rules, and its answer was lost: {e}")),
            Err(r) => return Err(format!("the kernel's answer was lost ({e}), and its rules cannot be read: {r}")),
        },
    }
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

/// What the kernel holds, beside `rs`.
#[cfg(target_os = "linux")]
fn kernels(rs: &Ruleset) -> std::io::Result<phai_fw::seen::Standing> {
    if on_phai().map_err(std::io::Error::other)? {
        phai_kernel::counters().map(|c| phai_kernel::standing(&c, rs))
    } else {
        phai_fw::net::table(&rs.table).map(|t| phai_fw::seen::standing(&t, rs))
    }
}

#[cfg(target_os = "linux")]
fn renew(path: Option<String>) -> Result<String, String> {
    use phai_fw::seen::{renew, Renew};
    let _held = file::hold(std::path::Path::new(file::LOCK)).map_err(|e| format!("{}: {e}; the rules from before stay", file::LOCK))?;
    let (rules, wrong) = match ruleset(path) {
        Ok(s) => (s.rules, s.wrong),
        Err(e) => (Ruleset::new(&[]), Some(e)),
    };
    let now = kernels(&rules).map_err(|e| format!("cannot ask the kernel for its rules: {e}; they stay as they are"))?;
    match renew(&now, wrong.map_or(Ok(()), Err)) {
        Renew::AsItIs(why) => Ok(why),
        Renew::Kept(why) => Err(format!("{why}; the rules from before stay")),
        Renew::PutIn => apply(&rules).map(|()| "put in again by this phai-fw".into()).map_err(|e| format!("{e}; the rules from before stay")),
    }
}

#[cfg(target_os = "linux")]
fn status(path: Option<String>) -> ExitCode {
    use phai_fw::seen::Standing;
    let file = ruleset(path);
    let none = Ruleset::new(&[]);
    let asked = kernels(file.as_ref().map_or(&none, |s| &s.rules)).map(|now| match (now, file) {
        (now, Ok(s)) => beside(now, &s),
        (Standing::NotThere(why), Err(_)) => Standing::NotThere(why),
        (_, Err(e)) => Standing::Differs(e),
    });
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
        Standing::Differs(why) if why == file::GONE => {
            println!("phai-fw: {why}");
            ExitCode::from(5)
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

/// The kernel holds what the file asks for, but the file is not whole or not there: said, never "as firewall.conf says".
#[cfg(target_os = "linux")]
fn beside(s: phai_fw::seen::Standing, set: &Set) -> phai_fw::seen::Standing {
    use phai_fw::seen::Standing;
    match (s, &set.wrong) {
        (Standing::AsConf(_), Some(w)) => Standing::Differs(w.clone()),
        (Standing::Differs(why), Some(w)) if w == file::GONE => Standing::Differs(format!("there is no firewall.conf, and the rules from before are still there ({why}); phai-fw apply closes every port, phai-fw restore brings the file back")),
        (s, _) => s,
    }
}

#[cfg(target_os = "linux")]
fn off() -> Result<(), String> {
    if on_phai()? {
        return phai_kernel::send(&phai_kernel::open()).map_err(|e| e.to_string());
    }
    let (batch, ack) = phai_fw::nft::remove("phai", 1);
    phai_fw::net::send_batch(&batch, ack).map_err(|e| match e {
        phai_fw::net::Failed::Refused(e) => e.to_string(),
        phai_fw::net::Failed::Unsure(e) => format!("sent, and the kernel's answer was lost ({e}): phai-fw status"),
    })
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
fn renew(_: Option<String>) -> Result<String, String> {
    apply(&Ruleset::new(&[])).map(|()| String::new())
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
