//! `phai-dhcp serve`: Phai Server's แจกที่อยู่ IP role (blueprint 7.1 decision 50), the daemon
//! around `phai_dhcp::server` (the pure machine, where RFC 2131 4.3 is).
//!
//! Files:
//! - `/etc/phai/dhcp.conf`: the settings, written by the role's own program; read at start and
//!   again on SIGHUP. Missing: the defaults (`Config::defaults`), which work.
//! - `/var/lib/phai-dhcp/server/leases` and `journal`: the leases. Each change is appended
//!   to the journal (a bound lease synced to the disk before its ACK leaves, RFC 2131 4.3.2's
//!   "commit"), and the whole file is written again (then the journal emptied) when the journal
//!   has grown past the leases, each hour and at stop: so a message costs the same however many
//!   leases there are.
//! - `/run/phai-dhcp-server/status`: how it is, for the role's program and `phaid`.
//! - `/run/phai-dhcp-server/names`: the office's names from the leases, for the DNS role.
//!
//! Who it runs as: root only to start. Before serving it becomes its own user `phai-dhcp`
//! (phai_sys::account; made when it is not there), keeping CAP_NET_BIND_SERVICE (port 67 is bound
//! again each time the settings or the LAN's address change) and CAP_NET_RAW (packet sockets:
//! answers to clients with no address yet, the look for other servers, ARP checks), nothing else.
//! Its two folders are that user's; leases an older phai-dhcp wrote as root in /var/lib/phai-dhcp
//! are moved into `server/` and given to it. If it cannot become its user, it does not serve.
//!
//! What it bears:
//! - Another DHCP server on the network (the router's, most often): found by a DISCOVER at start
//!   and every five minutes; while one answers this server answers nobody (two servers giving one
//!   network's addresses give the same address twice), unless the settings say `others = allow`.
//!   The status says which server it is, so its program can tell the owner to turn it off.
//! - This server's own address coming from DHCP: a DHCP server must keep its address, so it
//!   refuses until the address is fixed (turning the role on does that, `phaid`).
//! - No address yet, a cable out, the settings wrong: it waits and says why, and tries again.
//! - A flood of DISCOVERs: each costs one look-up and at most three ARP checks of 0.2 s.
//! - The clock set at boot (no battery): leases are kept in Unix time; an address that looks
//!   free after a jump forward is still checked by ARP before it is offered.

use phai_dhcp::net::{self, Packet, ETH_P_IP};
use phai_dhcp::server::{self, Config, Dest, Event, Server};
use phai_dhcp::{ip, Message, CLIENT_PORT, SERVER_PORT};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SETTINGS: &str = "/etc/phai/dhcp.conf";
use phai_dhcp::{SERVER_JOURNAL as JOURNAL, SERVER_LEASES as LEASES, SERVER_NAMES as NAMES, SERVER_STATUS as STATUS};
/// Where an older phai-dhcp (root's) kept its leases, status and names.
const OLD_LEASES: &str = "/var/lib/phai-dhcp/server.leases";
const OLD_JOURNAL: &str = "/var/lib/phai-dhcp/server.journal";
const OLD_RUN: [&str; 2] = ["/run/phai-dhcp-server.status", "/run/phai-dhcp-server.names"];
/// The DNS role turned on: clients are given this server as their name server.
const DNS_ON: &str = "/etc/runlevels/default/phai-dns";

/// How long an address may take to answer ARP.
const ARP_WAIT: Duration = Duration::from_millis(200);
/// How often other servers are looked for, and how long their answers are waited for.
const PROBE_EVERY: u64 = 300;
const PROBE_WINDOW: Duration = Duration::from_secs(3);

static STOP: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

extern "C" fn on_stop(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}
extern "C" fn on_hup(_: i32) {
    RELOAD.store(true, Ordering::SeqCst);
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn log(s: &str) {
    eprintln!("{} {s}", phai_dhcp::stamp(now()));
}

/// Written whole and renamed into place, so a reader never sees half of it.
fn write_atomic(path: &str, text: &str, sync: bool) -> std::io::Result<()> {
    let tmp = format!("{path}.new");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    if sync {
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// What the status file says (`key = value` lines; `state` first).
struct Status {
    state: &'static str,
    reason: String,
    others: Vec<Ipv4Addr>,
}

fn write_status(st: &Status, s: Option<&Server>, t: u64) {
    let mut out = format!("state = {}\nsince = {t}\n", st.state);
    if !st.reason.is_empty() {
        out += &format!("reason = {}\n", st.reason.replace('\n', " / "));
    }
    if let Some(s) = s {
        let c = &s.cfg;
        out += &format!("interface = {}\nserver = {}/{}\npool = {} {} {}\n", c.interface, c.server, c.prefix, c.start, c.end, c.pool_size());
        out += &format!("leases = {}\n", s.active(t).len());
    }
    if !st.others.is_empty() {
        out += &format!("others = {}\n", st.others.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "));
    }
    let _ = write_atomic(STATUS, &out, false);
}

/// The settings over the defaults of the interface they name (or the one with the default
/// route), and that interface's index and hardware address. Err: why it cannot serve now.
fn load() -> Result<(Config, u32, [u8; 6]), (&'static str, String)> {
    let text = match std::fs::read_to_string(SETTINGS) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(("settings", format!("{SETTINGS}: {e}"))),
    };
    let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let default = server::default_route(&route);
    let iface = match server::interface_of(&text).or_else(|| default.as_ref().map(|d| d.0.clone())) {
        Some(i) if crate::valid(&i) => i,
        Some(i) => return Err(("settings", format!("interface {i:?} is not an interface name"))),
        None => return Err(("waiting", "no network yet: no interface named and no default route".into())),
    };
    let here = phai_discover::net::here();
    let Some((addr, _, prefix, _)) = here.v4.iter().find(|(_, _, _, link)| *link == iface).cloned() else {
        // why it has none, as Phai DHCP tells people (its state words read these three)
        let flags = std::fs::read_to_string(format!("/sys/class/net/{iface}/flags")).ok();
        let up = flags.as_deref().and_then(|f| u32::from_str_radix(f.trim().trim_start_matches("0x"), 16).ok()).map(|f| f & 1 != 0);
        return Err(("waiting", match up {
            None => format!("there is no card {iface}"),
            Some(false) => format!("{iface} is down"),
            Some(true) => format!("{iface} has no IPv4 address yet"),
        }));
    };
    if phai_dhcp::client_running(&iface) {
        return Err(("dynamic", format!("this server's own address on {iface} ({addr}) comes from DHCP: a DHCP server needs a fixed address")));
    }
    let router = default.filter(|d| d.0 == iface).map(|d| d.1);
    let mut defaults = Config::defaults(&iface, addr, prefix, router);
    // the link itself: it points where rc-update points (/etc/init.d), which Phai need not have
    if std::fs::symlink_metadata(DNS_ON).is_err() {
        // no DNS role here: give clients the name servers this server itself uses
        let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
        let up: Vec<Ipv4Addr> = resolv
            .lines()
            .filter_map(|l| l.trim().strip_prefix("nameserver"))
            .filter_map(|a| a.trim().parse::<Ipv4Addr>().ok())
            .filter(|a| !a.is_loopback() && *a != addr)
            .take(3)
            .collect();
        defaults.dns = if up.is_empty() { router.into_iter().collect() } else { up };
    }
    let cfg = Config::parse(&text, defaults).map_err(|p| ("settings", p.iter().map(|p| format!("line {}: {}", p.line, p.message)).collect::<Vec<_>>().join("\n")))?;
    let index = net::index(&iface).map_err(|e| ("waiting", format!("{iface}: {e}")))?;
    let mac = net::mac(&iface).map_err(|e| ("waiting", format!("{iface}: {e}")))?;
    Ok((cfg, index, mac))
}

fn read_leases() -> Vec<server::Binding> {
    let base = std::fs::read_to_string(LEASES).unwrap_or_default();
    let journal = std::fs::read_to_string(JOURNAL).unwrap_or_default();
    // a journal cut short by a crash ends without a line break: its last line is skipped
    server::parse_leases(&format!("{base}\n{journal}"))
}

/// The leases written whole, then the journal emptied. A crash between the two leaves the journal
/// to be read again on top: every line in it is older than the file, and the last line for each
/// address is the state the file holds, so reading it again changes nothing that matters.
fn compact(s: &Server, journal: &mut Option<std::fs::File>, lines: &mut usize) {
    if let Err(e) = write_atomic(LEASES, &server::leases_text(s.bindings()), true) {
        log(&format!("writing {LEASES}: {e}"));
        return;
    }
    *journal = None;
    let _ = std::fs::write(JOURNAL, "");
    *lines = 0;
}

fn append(journal: &mut Option<std::fs::File>, line: &str, sync: bool) {
    if journal.is_none() {
        *journal = std::fs::OpenOptions::new().create(true).append(true).open(JOURNAL).ok();
    }
    if let Some(f) = journal {
        let r = f.write_all(line.as_bytes()).and_then(|_| if sync { f.sync_data() } else { Ok(()) });
        if let Err(e) = r {
            log(&format!("{JOURNAL}: {e}"));
        }
    }
}

fn event_text(e: &Event) -> String {
    let m = |m: &[u8; 6]| server::mac_text(m);
    match e {
        Event::Offered(a, mac) => format!("offered {a} to {}", m(mac)),
        Event::Bound(a, mac, name) => format!("{a} to {}{}", m(mac), if name.is_empty() { String::new() } else { format!(" ({name})") }),
        Event::Refused(a, mac, why) => format!("refused {a} to {}: {why}", m(mac)),
        Event::Released(a, mac) => format!("{a} given back by {}", m(mac)),
        Event::Declined(a, mac) => format!("{a} declined by {} (in use): set aside", m(mac)),
        Event::InUse(a) => format!("{a} answers ARP: set aside"),
        Event::PoolFull(mac) => format!("no address left for {}", m(mac)),
        Event::Ignored(why) => format!("ignored: {why}"),
    }
}

pub fn run() -> Result<(), String> {
    // SAFETY: the handlers only store to atomics.
    unsafe {
        signal(SIGTERM, on_stop);
        signal(SIGINT, on_stop);
        signal(SIGHUP, on_hup);
    }
    become_user()?;
    let mut said = String::new();
    loop {
        if STOP.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(STATUS);
            return Ok(());
        }
        RELOAD.store(false, Ordering::SeqCst);
        match load() {
            Ok((cfg, index, mac)) => serve(cfg, index, mac)?,
            Err((state, reason)) => {
                if reason != said {
                    log(&reason);
                    said = reason.clone();
                }
                write_status(&Status { state, reason, others: Vec::new() }, None, now());
                // a minute, or sooner when the settings change
                for _ in 0..60 {
                    if STOP.load(Ordering::SeqCst) || RELOAD.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }
}

/// Root no longer (the module says how and why): the user made when missing, its folders given to
/// it, an older phai-dhcp's leases moved in, then the drop. Before any thread; an error stops it.
fn become_user() -> Result<(), String> {
    use phai_sys::account::{drop_to, names, own_dir, system_user, CAP_NET_BIND_SERVICE, CAP_NET_RAW};
    let who = system_user(phai_dhcp::SERVER_USER, phai_dhcp::SERVER_STATE)?;
    std::fs::create_dir_all(phai_dhcp::SERVER_STATE).map_err(|e| format!("{}: {e}", phai_dhcp::SERVER_STATE))?;
    // an older phai-dhcp's leases: moved, never over newer ones (a plain file only, not a link)
    for (old, new) in [(OLD_LEASES, LEASES), (OLD_JOURNAL, JOURNAL)] {
        let plain = std::fs::symlink_metadata(old).is_ok_and(|m| m.file_type().is_file());
        if plain && std::fs::symlink_metadata(new).is_err() {
            match std::fs::rename(old, new) {
                Ok(()) => log(&format!("{old} moved to {new}")),
                Err(e) => return Err(format!("moving {old} to {new}: {e}")),
            }
        }
    }
    for (dir, mode) in [(phai_dhcp::SERVER_RUN, 0o755), (phai_dhcp::SERVER_STATE, 0o755)] {
        own_dir(dir, who, mode).map_err(|e| format!("{dir}: {e}"))?;
    }
    for old in OLD_RUN {
        let _ = std::fs::remove_file(old);
    }
    let keep = [CAP_NET_BIND_SERVICE, CAP_NET_RAW];
    drop_to(who, &keep).map_err(|e| format!("could not become {}: {e}; not serving", phai_dhcp::SERVER_USER))?;
    log(&format!("running as {} ({}:{}) with {}", phai_dhcp::SERVER_USER, who.0, who.1, names(&keep)));
    Ok(())
}

/// Serves until stopped or the settings change (Ok: load again).
fn serve(cfg: Config, index: u32, mac: [u8; 6]) -> Result<(), String> {
    let iface = cfg.interface.clone();
    let me = cfg.server;
    let sock = net::udp_socket(&iface, SERVER_PORT).map_err(|e| format!("{iface} port 67: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_millis(250))).map_err(|e| e.to_string())?;
    let frames = Packet::sender(index, ETH_P_IP).map_err(|e| format!("{iface} packet socket: {e}"))?;
    let mut s = Server::new(cfg, read_leases());
    s.tidy(now());
    let mut journal: Option<std::fs::File> = None;
    let mut lines = 0usize;
    compact(&s, &mut journal, &mut lines);
    log(&format!("serving {} - {} on {iface} as {me}", s.cfg.start, s.cfg.end));

    let mut seed = [0u8; 4];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed));
    let mut xid = u32::from_ne_bytes(seed);
    let mut probe: Option<(u32, Packet, Instant)> = None;
    let mut probe_due = 0u64;
    let mut others: Vec<Ipv4Addr> = Vec::new();
    let mut found: Vec<Ipv4Addr> = Vec::new();
    let mut last_tidy = now();
    let mut last_compact = now();
    let mut names_due = true;
    let status = |s: &Server, others: &[Ipv4Addr]| {
        let (state, reason) = if others.is_empty() || s.cfg.allow_others {
            ("serving", String::new())
        } else {
            ("refused", format!("another DHCP server answers on {iface}: {}", others.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")))
        };
        write_status(&Status { state, reason, others: others.to_vec() }, Some(s), now());
    };
    status(&s, &others);

    let mut buf = vec![0u8; 1500];
    loop {
        let t = now();
        if STOP.load(Ordering::SeqCst) || RELOAD.load(Ordering::SeqCst) {
            compact(&s, &mut journal, &mut lines);
            let _ = std::fs::write(NAMES, server::names_text(&server::names(&s.cfg, s.bindings(), t)));
            if STOP.load(Ordering::SeqCst) {
                log("stopped");
                let _ = std::fs::remove_file(STATUS);
            } else {
                log("settings changed: loading them again");
            }
            return Ok(());
        }
        // other servers: a DISCOVER now and then, their OFFERs heard on a packet socket for a few seconds
        if probe.is_none() && t >= probe_due {
            probe_due = t + PROBE_EVERY;
            xid = xid.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match Packet::open(index) {
                Ok(p) => {
                    let m = server::probe(mac, xid);
                    let pkt = ip::udp_packet(Ipv4Addr::UNSPECIFIED, Ipv4Addr::BROADCAST, CLIENT_PORT, SERVER_PORT, &m.to_bytes());
                    if let Err(e) = p.broadcast(&pkt) {
                        log(&format!("looking for other servers: {e}"));
                    }
                    found.clear();
                    probe = Some((xid, p, Instant::now()));
                }
                Err(e) => log(&format!("looking for other servers: {e}")),
            }
        }
        if let Some((pxid, p, began)) = &probe {
            while let Some(n) = p.recv(&mut buf, Duration::from_millis(1)) {
                if let Some((src, CLIENT_PORT, payload)) = ip::parse_udp(&buf[..n]) {
                    if let Some(other) = Message::parse(payload).ok().and_then(|m| server::other_server(&m, *pxid, me, src)) {
                        if !found.contains(&other) {
                            found.push(other);
                        }
                    }
                }
            }
            if began.elapsed() >= PROBE_WINDOW {
                probe = None;
                if found != others {
                    if found.is_empty() {
                        log("no other DHCP server answers now");
                    } else {
                        log(&format!("another DHCP server answers: {}{}", found.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", "), if s.cfg.allow_others { " (others = allow: serving still)" } else { ": answering nobody while it does" }));
                    }
                    others = found.clone();
                    status(&s, &others);
                }
            }
        }
        if t >= last_tidy + 60 {
            last_tidy = t;
            s.tidy(t);
            names_due = true;
            status(&s, &others);
        }
        if lines > 1000 + s.bindings().count() || t >= last_compact + 3600 {
            last_compact = t;
            compact(&s, &mut journal, &mut lines);
        }
        if names_due {
            names_due = false;
            let _ = write_atomic(NAMES, &server::names_text(&server::names(&s.cfg, s.bindings(), t)), false);
            // the count of leases with them: Phai DHCP's "ใช้ไป N" agrees with its list (a minute behind until 2026-12-09)
            status(&s, &others);
        }

        let Ok((n, _)) = sock.recv_from(&mut buf) else { continue };
        let Ok(m) = Message::parse(&buf[..n]) else { continue };
        if m.chaddr == mac {
            continue; // our own probe, if it ever comes back here
        }
        if !others.is_empty() && !s.cfg.allow_others {
            continue;
        }
        let mut in_use = |a: Ipv4Addr| net::arp_in_use(index, &mac, me, a, ARP_WAIT).unwrap_or(false);
        let reply = s.answer(&m, t, &mut in_use);
        // each change to the journal; a bound lease on the disk before its ACK leaves
        for e in std::mem::take(&mut s.events) {
            log(&event_text(&e));
            let a = match &e {
                Event::Bound(a, ..) | Event::Released(a, _) | Event::Declined(a, _) | Event::InUse(a) => *a,
                _ => continue,
            };
            if let Some(line) = s.binding(a).and_then(server::lease_line) {
                append(&mut journal, &line, matches!(e, Event::Bound(..)));
                lines += 1;
            }
            names_due |= matches!(e, Event::Bound(..) | Event::Released(..));
        }
        s.changed = false;
        if let Some(r) = reply {
            let bytes = r.msg.to_bytes();
            let sent = match r.to {
                Dest::Relay(a) => sock.send_to(&bytes, SocketAddrV4::new(a, SERVER_PORT)).map(|_| ()),
                Dest::Unicast(a) => sock.send_to(&bytes, SocketAddrV4::new(a, CLIENT_PORT)).map(|_| ()),
                Dest::Broadcast => sock.send_to(&bytes, SocketAddrV4::new(Ipv4Addr::BROADCAST, CLIENT_PORT)).map(|_| ()),
                Dest::Frame(a, hw) => frames.send(&ip::udp_packet(me, a, SERVER_PORT, CLIENT_PORT, &bytes), &hw),
            };
            if let Err(e) = sent {
                log(&format!("sending to {:?}: {e}", r.to));
            }
        }
    }
}

/// `phai-dhcp leases`: the leases in use now, for a person at the console.
pub fn leases() -> Result<(), String> {
    let t = now();
    let s = Server::new(Config::defaults("", Ipv4Addr::UNSPECIFIED, 24, None), read_leases());
    let active = s.active(t);
    if active.is_empty() {
        println!("no leases");
    }
    for b in active {
        println!("{:<15} {}  {:>6} min  {}", b.ip, server::mac_text(&b.mac), (b.until - t) / 60, b.name);
    }
    Ok(())
}
