//! Linux TUN interface (`/dev/net/tun`, `linux/if_tun.h`), `NETLINK_ROUTE` socket configuration,
//! privilege drop to user `phai-vpn` (`CapEff = CapPrm = CapBnd = 0`, `NoNewPrivs = 1`), `poll(2)`
//! packet loop, inside-tunnel TLS 1.3 login gate (`SO_BINDTODEVICE`), and WireGuard client runner
//! (`docs/vpn.md` วพ2–วพ3).

#![allow(unsafe_code)]

use std::ffi::{c_char, c_ulong};
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phai_crypto::x25519;
use phai_json::Value;
use phai_ssh::guard::Guard;

use crate::client::{ClientConfig, ClientTunnel};
use crate::conf::{decode_key, encode_key, format_ipv4, Ipv4Net, Reach, VpnConfig};
use crate::engine::{AuthState, PeerStatus, UdpOutcome, VpnEngine};
use crate::gate::{
    handle_gate_exchange, read_gate_request, url_encode, write_http_response, DirectoryUsers,
    TotpStore,
};
use crate::rtnetlink::{
    build_newaddr_ipv4, build_newlink_up_mtu, build_newroute_ipv4, build_route_ipv4, connected_routes, default_gateway,
    parse_nl_errors, parse_proc_net_route, tunnel_routes, NETLINK_ROUTE,
};
use crate::{DEFAULT_MTU, GATE_PORT};

pub const USER: &str = "phai-vpn";
pub const DEFAULT_CONF: &str = "/etc/phai/vpn.conf";
pub const KEY_DIR: &str = "/etc/phai/vpn";
pub const SERVER_KEY_PATH: &str = "/etc/phai/vpn/server.key";
pub const SERVER_PUB_PATH: &str = "/etc/phai/vpn/server.pub";
pub const TOTP_PATH: &str = "/etc/phai/vpn/totp.json";
pub const STATE_DIR: &str = "/var/lib/phai-vpn";
pub const TOTP_USED_PATH: &str = "/var/lib/phai-vpn/totp-used.json";
pub const RUN_DIR: &str = "/run/phai-vpn";
pub const STATUS_PATH: &str = "/run/phai-vpn/status";
pub const PEERS_PATH: &str = "/run/phai-vpn/peers.json";
/// The log, in a folder of the daemon's own so it can turn it over (1 MiB, then `.1`) after the drop.
pub const LOG_DIR: &str = "/var/log/phai-vpn";
pub const LOG_PATH: &str = "/var/log/phai-vpn/phai-vpn.log";
const LOG_MAX: u64 = 1 << 20;

const OFFICE_TLS_CERT: &str = "/etc/phai/tls/vpn.der";
const OFFICE_TLS_KEY: &str = "/etc/phai/tls/vpn.key";
const OFFICE_CA_CERT: &str = "/etc/phai/tls/ca.der";
const OFFICE_CA_KEY: &str = "/etc/phai/tls/ca.key";
const LOCAL_GATE_CERT: &str = "/etc/phai/vpn/gate.der";
const LOCAL_GATE_KEY: &str = "/etc/phai/vpn/gate.key";
const LOCAL_GATE_CA: &str = "/etc/phai/vpn/gate-ca.der";
/// The gate's own authority's key, root's alone: kept so a new gate certificate is signed by the same
/// authority the devices were given.
const LOCAL_GATE_CA_KEY: &str = "/etc/phai/vpn/gate-ca.key";

/// Sign-ins at once; each must send its whole request within [`GATE_REQUEST_TIME`], so a few locked
/// devices holding connections open cannot shut the gate for the others.
const MAX_GATE_CONNECTIONS: usize = 64;
const GATE_REQUEST_TIME: Duration = Duration::from_secs(15);

static STOP: AtomicBool = AtomicBool::new(false);

// SAFETY: standard POSIX and Linux libc system calls linked by musl/glibc.
unsafe extern "C" {
    fn close(fd: i32) -> i32;
    fn ioctl(fd: i32, req: c_ulong, ...) -> i32;
    fn if_nametoindex(name: *const c_char) -> u32;
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout_ms: i32) -> i32;
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}


const POLLIN: i16 = 0x0001;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const POLLNVAL: i16 = 0x0020;
/// Packets taken from one side in one turn of the loop at most: a flood on the UDP port cannot hold
/// the loop, so the tunnel's other side, the timers and the 2-second revocation check still run.
const BUDGET: usize = 256;
const O_NONBLOCK: i32 = 0o4000;
const TUNSETIFF: c_ulong = 0x4004_54ca;
const IFF_TUN_NO_PI: i16 = 0x0001 | 0x1000;

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;
const SOL_SOCKET: i32 = 1;
const SO_RCVTIMEO: i32 = 20;
const SO_BINDTODEVICE: i32 = 25;

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGPIPE: i32 = 13;
const SIGTERM: i32 = 15;

extern "C" fn on_stop(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}
extern "C" fn ignore_sig(_: i32) {}

fn install_signals() {
    // SAFETY: signal handlers only set an AtomicBool or do nothing.
    unsafe {
        signal(SIGPIPE, ignore_sig);
        signal(SIGHUP, ignore_sig);
        signal(SIGTERM, on_stop);
        signal(SIGINT, on_stop);
    }
}

pub fn urandom_32() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| format!("/dev/urandom: {e}"))?;
    Ok(b)
}

/// /dev/urandom kept open from the start (before the drop), read for each handshake. When it cannot
/// be read the packet that needed it is dropped: a handshake is never made with zeros.
struct Random(File);

impl Random {
    fn open() -> Result<Random, String> {
        File::open("/dev/urandom").map(Random).map_err(|e| format!("/dev/urandom: {e}"))
    }
    fn take(&mut self) -> Option<[u8; 32]> {
        let mut b = [0u8; 32];
        self.0.read_exact(&mut b).ok().map(|_| b)
    }
}

/// Waits for the UDP socket (`fds[0]`) or the tunnel (`fds[1]`). An error on the tunnel (phai-vpn0
/// deleted under it) ends the loop with a reason, not a spin at full speed; an error on the UDP socket
/// (an ICMP "unreachable" from a server restarting) is taken off it, so it is not reported again.
fn wait(fds: &mut [PollFd; 2], udp: &UdpSocket) -> Result<(), String> {
    // SAFETY: `fds` holds 2 valid `PollFd` entries owned by the caller.
    let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, 500) };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(format!("poll: {e}"));
        }
        fds[0].revents = 0;
        fds[1].revents = 0;
    }
    if fds[1].revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
        return Err("the tunnel device is gone (removed under phai-vpn)".into());
    }
    if fds[0].revents & (POLLERR | POLLNVAL) != 0 {
        let _ = udp.take_error();
    }
    Ok(())
}

fn now_unix() -> (u64, u32) {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (d.as_secs(), d.subsec_nanos())
}

struct TunDevice {
    file: File,
    ifindex: u32,
}

impl TunDevice {
    fn create(name: &str) -> Result<TunDevice, String> {
        if name.is_empty() || name.len() > 15 || name.as_bytes().contains(&0) {
            return Err(format!("invalid interface name {name:?} (1..=15 ASCII bytes)"));
        }
        let file = File::options()
            .read(true)
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open("/dev/net/tun")
            .map_err(|e| format!("/dev/net/tun: {e}"))?;
        let mut ifr = [0u8; 40];
        ifr[..name.len()].copy_from_slice(name.as_bytes());
        ifr[16..18].copy_from_slice(&IFF_TUN_NO_PI.to_ne_bytes());
        // SAFETY: `ifr` is a 40-byte `struct ifreq` buffer valid for `TUNSETIFF`.
        if unsafe { ioctl(file.as_raw_fd(), TUNSETIFF, ifr.as_mut_ptr()) } < 0 {
            return Err(format!("TUNSETIFF {name}: {}", io::Error::last_os_error()));
        }
        let mut cname = [0u8; 16];
        cname[..name.len()].copy_from_slice(name.as_bytes());
        // SAFETY: `cname` is NUL-terminated (16 bytes, `name.len() <= 15`).
        let ifindex = unsafe { if_nametoindex(cname.as_ptr() as *const c_char) };
        if ifindex == 0 {
            return Err(format!("if_nametoindex {name}: {}", io::Error::last_os_error()));
        }
        Ok(TunDevice { file, ifindex })
    }

    fn raw_fd(&self) -> i32 {
        self.file.as_raw_fd()
    }

    fn read_packet(&self, buf: &mut [u8]) -> io::Result<usize> {
        (&self.file).read(buf)
    }

    fn write_packet(&self, pkt: &[u8]) -> io::Result<()> {
        (&self.file).write_all(pkt)
    }
}

fn send_rtnetlink(msg: &[u8], seq: u32, allow_eexist: bool) -> Result<(), String> {
    // SAFETY: plain `socket(2)` creating a `NETLINK_ROUTE` descriptor.
    let fd = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE) };
    if fd < 0 {
        return Err(format!("NETLINK_ROUTE socket: {}", io::Error::last_os_error()));
    }
    let res = (|| {
        let mut sa = [0u8; 12];
        sa[0..2].copy_from_slice(&(AF_NETLINK as u16).to_ne_bytes());
        // SAFETY: `sa` is a 12-byte `struct sockaddr_nl`.
        if unsafe { bind(fd, sa.as_ptr(), 12) } < 0 {
            return Err(format!("netlink bind: {}", io::Error::last_os_error()));
        }
        let mut tv = [0u8; 16];
        tv[0..8].copy_from_slice(&3i64.to_ne_bytes());
        // SAFETY: `tv` is a 16-byte `struct timeval`.
        unsafe { setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, tv.as_ptr(), 16) };
        // SAFETY: kernel reads `msg.len()` bytes from `msg`.
        if unsafe { send(fd, msg.as_ptr(), msg.len(), 0) } < 0 {
            return Err(format!("netlink send: {}", io::Error::last_os_error()));
        }
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: kernel writes at most `buf.len()` bytes into `buf`.
            let n = unsafe { recv(fd, buf.as_mut_ptr(), buf.len(), 0) };
            if n < 0 {
                return Err(format!("netlink recv: {}", io::Error::last_os_error()));
            }
            for (s, err) in parse_nl_errors(&buf[..n as usize]) {
                if s == seq {
                    if err == 0 || (allow_eexist && err == 17) {
                        return Ok(());
                    }
                    return Err(format!(
                        "netlink seq {seq}: {}",
                        io::Error::from_raw_os_error(err)
                    ));
                }
            }
        }
    })();
    // SAFETY: closing our netlink descriptor.
    unsafe { close(fd) };
    res
}

fn configure_tun_network(
    ifindex: u32,
    mtu: usize,
    addr: Ipv4Net,
    routes: &[Ipv4Net],
) -> Result<(), String> {
    let mut seq = 1u32;
    send_rtnetlink(&build_newlink_up_mtu(seq, ifindex, mtu as u32), seq, false)?;
    seq += 1;
    send_rtnetlink(&build_newaddr_ipv4(seq, ifindex, addr), seq, true)?;
    for &r in routes {
        seq += 1;
        send_rtnetlink(&build_newroute_ipv4(seq, ifindex, r), seq, true)?;
    }
    Ok(())
}

fn bind_socket_to_device(fd: i32, iface: &str) -> Result<(), String> {
    let mut cstr = Vec::with_capacity(iface.len() + 1);
    cstr.extend_from_slice(iface.as_bytes());
    cstr.push(0);
    // SAFETY: `cstr` is a NUL-terminated interface name passed to `SO_BINDTODEVICE`.
    let rc = unsafe { setsockopt(fd, SOL_SOCKET, SO_BINDTODEVICE, cstr.as_ptr(), cstr.len() as u32) };
    if rc < 0 {
        Err(format!("SO_BINDTODEVICE {iface}: {}", io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

fn group_gid(name: &str) -> Option<u32> {
    let text = std::fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 2 && f[0] == name).then(|| f[2].parse().ok())?
    })
}

/// Drops from `root` to `(uid, gid)` with no capabilities and `NoNewPrivs`, keeping the `shadow`
/// group always, whatever `auth` is: the directory's closed and expired accounts are read from
/// /etc/shadow, so a key-only device of a closed account is cut too (phai_sys's `drop_to`, grown to
/// keep groups; no copy of it here). With no `shadow` group it does not start: it could not tell who
/// is closed.
fn drop_privileges(who: (u32, u32)) -> Result<(), String> {
    let sgid = group_gid("shadow").ok_or("no group shadow: phai-vpn could not tell whose account is closed, so it does not start")?;
    phai_sys::account::drop_to_with_groups(who, &[], &[sgid])
}

pub fn load_or_create_server_key(who_gid: Option<u32>) -> Result<([u8; 32], [u8; 32]), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(KEY_DIR).map_err(|e| format!("{KEY_DIR}: {e}"))?;
    let _ = std::fs::set_permissions(KEY_DIR, std::fs::Permissions::from_mode(0o755));
    if let Ok(text) = std::fs::read_to_string(SERVER_KEY_PATH) {
        let priv_key = decode_key(text.trim())
            .ok_or_else(|| format!("{SERVER_KEY_PATH}: invalid base64 private key"))?;
        let pub_key = x25519::public(&priv_key);
        return Ok((priv_key, pub_key));
    }
    let priv_key = urandom_32()?;
    let pub_key = x25519::public(&priv_key);
    crate::write_secret(SERVER_KEY_PATH, format!("{}\n", encode_key(&priv_key)).as_bytes(), 0o640, who_gid)
        .map_err(|e| format!("{SERVER_KEY_PATH}: {e}"))?;
    std::fs::write(SERVER_PUB_PATH, format!("{}\n", encode_key(&pub_key)))
        .map_err(|e| format!("{SERVER_PUB_PATH}: {e}"))?;
    let _ = std::fs::set_permissions(SERVER_PUB_PATH, std::fs::Permissions::from_mode(0o644));
    Ok((priv_key, pub_key))
}

/// The certificate the gate serves: whose it is and how long it is good for.
#[derive(Clone, Copy)]
struct GateCert {
    not_before: i64,
    not_after: i64,
    /// Made here (gate.der), not the office's (tls/vpn.der, made by its own authority's keeper).
    local: bool,
}

/// Whether the running gate ends to have its certificate made again: when it has ended or is in its
/// last days, or when it is within a month of its end, is the gate's own (the office's is made again
/// by its keeper, not by a start of this one) and no device is connected.
fn restart_for_cert(c: GateCert, now: i64, connected: usize) -> bool {
    match crate::gate::cert_due(c.not_before, c.not_after, now) {
        crate::gate::CertDue::Keep => false,
        crate::gate::CertDue::Soon => c.local && connected == 0,
        crate::gate::CertDue::Now => true,
    }
}

/// The gate's TLS: the office's certificate while it is good, else the gate's own, made again from
/// the gate's own authority when it ends within [`crate::gate::CERT_RENEW_BEFORE`] (the authority is
/// kept, so the devices that trust gate-ca.der go on trusting the new one).
fn load_or_make_gate_tls(
    server_ip: [u8; 4],
    who_gid: u32,
) -> Result<(phai_tls::server::ServerConfig, GateCert), String> {
    use crate::gate::{cert_due, CertDue};
    use std::os::unix::fs::PermissionsExt;
    let now = now_unix().0 as i64;
    let try_pair = |cert_p: &str, key_p: &str, ca_p: &str, keep: &dyn Fn(CertDue) -> bool| -> Option<(phai_tls::server::ServerConfig, GateCert)> {
        let cert = std::fs::read(cert_p).ok()?;
        let key_bytes = std::fs::read(key_p).ok()?;
        let key: [u8; 32] = key_bytes.as_slice().try_into().ok()?;
        let parsed = phai_tls::cert::Cert::parse(&cert)?;
        let pub_pt = phai_crypto::p256::public_key(&key)?;
        if !matches!(&parsed.key, phai_tls::cert::Key::P256(k) if k[..] == pub_pt[..]) {
            return None;
        }
        if !keep(cert_due(parsed.not_before, parsed.not_after, now)) {
            return None;
        }
        // a pair its authority's limits do not cover (made before บร1, a bare "vpn") is made again
        let limits = std::fs::read(ca_p).ok().and_then(|d| phai_tls::cert::Cert::parse(&d)).and_then(|c| c.constraints);
        if limits.is_some_and(|c| !c.allow(&parsed.dns_names, &parsed.ip_addrs)) {
            return None;
        }
        let mut chain = vec![cert];
        if let Ok(ca) = std::fs::read(ca_p) {
            chain.push(ca);
        }
        let when = GateCert { not_before: parsed.not_before, not_after: parsed.not_after, local: cert_p == LOCAL_GATE_CERT };
        Some((phai_tls::server::ServerConfig { chain, key, alpn: vec!["http/1.1".into()] }, when))
    };

    // the office's while it has not ended (its keeper makes it again); the gate's own only while it
    // has more than a month left, since here it can be made again
    if let Some(got) = try_pair(OFFICE_TLS_CERT, OFFICE_TLS_KEY, OFFICE_CA_CERT, &|d| d != CertDue::Now) {
        return Ok(got);
    }
    if let Some(got) = try_pair(LOCAL_GATE_CERT, LOCAL_GATE_KEY, LOCAL_GATE_CA, &|d| d == CertDue::Keep) {
        return Ok(got);
    }

    let new_ca = || -> Result<(Vec<u8>, [u8; 32], String), String> {
        let k = phai_tls::x509::key_from(urandom_32()?);
        let s: [u8; 16] = urandom_32()?[..16].try_into().unwrap_or([1; 16]);
        let ca = phai_tls::x509::make_ca("Phai VPN Gate CA", k, s, now).ok_or("could not build gate CA")?;
        Ok((ca.der, ca.key, "Phai VPN Gate CA".to_string()))
    };
    // an authority whose key is here and good for a month more: the office's, else the gate's own
    // kept one (gate-ca.key, root's alone); only when neither is, a new one, which devices must be given
    let usable_ca = |cert_p: &str, key_p: &str| -> Option<(Vec<u8>, [u8; 32], String)> {
        let der = std::fs::read(cert_p).ok()?;
        let k: [u8; 32] = std::fs::read(key_p).ok()?.as_slice().try_into().ok()?;
        let parsed = phai_tls::cert::Cert::parse(&der)?;
        let pub_pt = phai_crypto::p256::public_key(&k)?;
        if !matches!(&parsed.key, phai_tls::cert::Key::P256(p) if p[..] == pub_pt[..]) {
            return None;
        }
        if cert_due(parsed.not_before, parsed.not_after, now) != CertDue::Keep {
            return None;
        }
        // the new certificate names its issuer as phai-tls's x509 writes names (O=Phai, CN=...): only an
        // authority whose subject is written that way can be its issuer
        let cn = crate::gate::common_name(parsed.subject())?;
        Some((der, k, cn))
    };
    let (ca_der, ca_key, ca_cn) = match usable_ca(OFFICE_CA_CERT, OFFICE_CA_KEY).or_else(|| usable_ca(LOCAL_GATE_CA, LOCAL_GATE_CA_KEY)) {
        Some(ca) => ca,
        None => {
            let ca = new_ca()?;
            crate::write_secret(LOCAL_GATE_CA_KEY, &ca.1, 0o600, None).map_err(|e| format!("{LOCAL_GATE_CA_KEY}: {e}"))?;
            ca
        }
    };

    let srv_k = phai_tls::x509::key_from(urandom_32()?);
    let srv_serial: [u8; 16] = urandom_32()?[..16].try_into().unwrap_or([2; 16]);
    let names = vec!["vpn.home.arpa".to_string(), "vpn".to_string()];
    let ips = vec![IpAddr::V4(Ipv4Addr::from(server_ip))];
    // only the names the office's authority may sign (บร1: one outside, a bare "vpn", would have the
    // whole certificate refused), for 90 days as the office's roles' (บร2)
    let limits = phai_tls::cert::Cert::parse(&ca_der).and_then(|c| c.constraints);
    let (names, ips, _) = phai_tls::x509::keep_within(limits.as_ref(), names, ips);
    let srv = phai_tls::x509::make_server_days(&ca_cn, &ca_key, srv_k, &names, &ips, srv_serial, now, 90)
        .ok_or("could not sign gate server certificate")?;
    let parsed = phai_tls::cert::Cert::parse(&srv.der).ok_or("the new gate certificate does not read back")?;
    let ca_parsed = phai_tls::cert::Cert::parse(&ca_der).ok_or("the gate's authority does not read")?;
    if parsed.issuer() != ca_parsed.subject() || !parsed.signed_by(&ca_parsed) {
        return Err("the new gate certificate is not its authority's".into());
    }

    let _ = std::fs::write(LOCAL_GATE_CA, &ca_der);
    let _ = std::fs::set_permissions(LOCAL_GATE_CA, std::fs::Permissions::from_mode(0o644));
    std::fs::write(LOCAL_GATE_CERT, &srv.der).map_err(|e| format!("{LOCAL_GATE_CERT}: {e}"))?;
    // written in the office's register when the office's authority signed it (phaid's, บร1)
    if ca_der == std::fs::read(OFFICE_CA_CERT).unwrap_or_default() {
        use std::io::Write;
        let all: Vec<String> = names.iter().cloned().chain(ips.iter().map(|i| i.to_string())).collect();
        let line = format!("{}\t{}\tvpn gate\t{}\n", srv_serial.iter().map(|b| format!("{b:02x}")).collect::<String>(), parsed.not_after, all.join(","));
        let _ = std::fs::OpenOptions::new().append(true).create(true).open("/etc/phai/tls/issued").and_then(|mut f| f.write_all(line.as_bytes()));
    }
    let _ = std::fs::set_permissions(LOCAL_GATE_CERT, std::fs::Permissions::from_mode(0o644));
    crate::write_secret(LOCAL_GATE_KEY, &srv.key, 0o640, Some(who_gid)).map_err(|e| format!("{LOCAL_GATE_KEY}: {e}"))?;

    Ok((
        phai_tls::server::ServerConfig { chain: vec![srv.der, ca_der], key: srv.key, alpn: vec!["http/1.1".into()] },
        GateCert { not_before: parsed.not_before, not_after: parsed.not_after, local: true },
    ))
}

fn endpoint_to_bytes(addr: SocketAddr) -> Vec<u8> {
    match addr {
        SocketAddr::V4(v4) => {
            let mut b = Vec::with_capacity(6);
            b.extend_from_slice(&v4.ip().octets());
            b.extend_from_slice(&v4.port().to_be_bytes());
            b
        }
        SocketAddr::V6(v6) => {
            let mut b = Vec::with_capacity(18);
            b.extend_from_slice(&v6.ip().octets());
            b.extend_from_slice(&v6.port().to_be_bytes());
            b
        }
    }
}

fn bytes_to_endpoint(b: &[u8]) -> Option<SocketAddr> {
    match b.len() {
        6 => {
            let ip = Ipv4Addr::new(b[0], b[1], b[2], b[3]);
            let port = u16::from_be_bytes([b[4], b[5]]);
            Some(SocketAddr::new(IpAddr::V4(ip), port))
        }
        18 => {
            let oct: [u8; 16] = b[..16].try_into().ok()?;
            let port = u16::from_be_bytes([b[16], b[17]]);
            Some(SocketAddr::new(IpAddr::from(oct), port))
        }
        _ => None,
    }
}

fn atomic_write(path: &str, text: &str) {
    let tmp = format!("{path}.new");
    if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn write_status_files(
    cfg: &VpnConfig,
    server_pub: &[u8; 32],
    reason: Option<&str>,
    peers: &[PeerStatus],
) {
    let connected = peers.iter().filter(|p| p.connected).count();
    let unlocked = peers
        .iter()
        .filter(|p| p.connected && matches!(p.auth_state, AuthState::Unlocked { .. }))
        .count();
    let mut st = format!(
        "state = {}\nport = {}\nsubnet = {}\nreach = {}\nauth = {}\npublic-key = {}\ndevices = {}\nconnected = {}\nunlocked = {}\npid = {}\n",
        if reason.is_some() { "settings" } else { "serving" },
        cfg.port,
        cfg.subnet,
        cfg.reach.as_str(),
        cfg.auth.as_str(),
        encode_key(server_pub),
        peers.len(),
        connected,
        unlocked,
        std::process::id(),
    );
    if let Some(r) = reason {
        st.push_str(&format!("reason = {}\n", r.replace('\n', " ")));
    }
    atomic_write(STATUS_PATH, &st);

    let arr: Vec<Value> = peers
        .iter()
        .map(|p| {
            let endpoint_s = p
                .endpoint
                .as_deref()
                .and_then(bytes_to_endpoint)
                .map(|a| a.to_string())
                .unwrap_or_default();
            let auth_s = match p.auth_state {
                AuthState::Locked => "locked",
                AuthState::Unlocked { .. } => "unlocked",
            };
            Value::Object(vec![
                ("device".into(), Value::String(p.device.clone())),
                ("user".into(), Value::String(p.user.clone())),
                ("ip".into(), Value::String(format_ipv4(p.ip))),
                ("endpoint".into(), Value::String(endpoint_s)),
                ("connected".into(), Value::Bool(p.connected)),
                ("auth".into(), Value::String(auth_s.into())),
                ("rx_bytes".into(), Value::Number(p.rx_bytes as f64)),
                ("tx_bytes".into(), Value::Number(p.tx_bytes as f64)),
            ])
        })
        .collect();
    atomic_write(PEERS_PATH, &Value::Array(arr).to_json());
}

struct SharedServer {
    engine: Mutex<VpnEngine>,
    cfg: Mutex<VpnConfig>,
    dir: Mutex<DirectoryUsers>,
    totp: Mutex<TotpStore>,
    tls: Mutex<Arc<phai_tls::server::ServerConfig>>,
    guard: Guard,
    active_gate: AtomicUsize,
    log: Mutex<Option<(File, u64)>>,
}

impl SharedServer {
    fn log_line(&self, msg: &str) {
        let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if l.as_ref().is_some_and(|(_, sz)| *sz > LOG_MAX) {
            *l = None;
            let _ = std::fs::rename(LOG_PATH, format!("{LOG_PATH}.1"));
        }
        if l.is_none() {
            *l = File::options().append(true).create(true).mode(0o640).custom_flags(0o400000 /* O_NOFOLLOW */).open(LOG_PATH).ok().map(|f| {
                let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                (f, sz)
            });
        }
        let ts = now_unix().0;
        let line = format!("{ts} {msg}\n");
        if let Some((f, sz)) = l.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                *sz += line.len() as u64;
            }
        }
    }

    fn save_totp_used(&self, store: &TotpStore) {
        let pairs: Vec<(String, Value)> = store
            .entries
            .iter()
            .filter_map(|(u, e)| e.last_step.map(|s| (u.clone(), Value::Number(s as f64))))
            .collect();
        atomic_write(TOTP_USED_PATH, &Value::Object(pairs).to_json());
    }
}

fn load_totp_with_used() -> TotpStore {
    let mut store = TotpStore::parse(&std::fs::read_to_string(TOTP_PATH).unwrap_or_default());
    if let Ok(Value::Object(used_map)) =
        phai_json::parse(&std::fs::read_to_string(TOTP_USED_PATH).unwrap_or_default())
    {
        for (u, v) in used_map {
            if let (Some(entry), Value::Number(n)) = (store.entries.get_mut(&u), v) {
                if n >= 0.0 {
                    let s = n as u64;
                    entry.last_step = Some(entry.last_step.map_or(s, |old| old.max(s)));
                }
            }
        }
    }
    store
}

fn verify_shadow_password(login: &str, pass: &str, now_secs: u64) -> bool {
    let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
    let entry = if login.is_empty() {
        None
    } else {
        phai_ssh::auth::shadow_entry(&shadow, login)
    };
    let open = entry.as_ref().is_some_and(|e| {
        !phai_ssh::auth::locked(&e.hash)
            && !e.expired(now_secs / 86400)
            && e.hash.starts_with("$6$")
    });
    let hash = entry
        .as_ref()
        .filter(|_| open)
        .map(|e| e.hash.as_str())
        .unwrap_or(phai_ssh::auth::STAND_IN_HASH);
    let ok = phai_crypto::shacrypt::verify(pass.as_bytes(), hash);
    ok && open && hash != phai_ssh::auth::STAND_IN_HASH
}

fn serve_gate_client(stream: TcpStream, peer: SocketAddr, shared: Arc<SharedServer>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let IpAddr::V4(v4) = peer.ip() else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    let client_ip = v4.octets();
    let now = now_unix().0;
    let ticket = match shared.guard.admit(peer.ip(), now) {
        Ok(t) => t,
        Err(_) => {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
    };
    let tls_cfg = shared.tls.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut tls = match phai_tls::Tls::accept(stream, &tls_cfg) {
        Ok(t) => t,
        Err(e) => {
            shared.log_line(&format!("gate {}: TLS handshake failed: {e:?}", peer.ip()));
            return;
        }
    };

    let request = {
        let mut timed = crate::gate::Deadline { inner: &mut tls, until: std::time::Instant::now() + GATE_REQUEST_TIME };
        read_gate_request(&mut timed)
    };
    if let Some(req) = request {
        let cfg = shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let dir = shared.dir.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let cur_state = shared
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .statuses(now)
            .into_iter()
            .find(|s| s.ip == client_ip)
            .map(|s| s.auth_state)
            .unwrap_or(AuthState::Locked);

        let tried = crate::gate::sign_in_tried(&req, client_ip, &cfg, cur_state);
        let mut totp_guard = shared.totp.lock().unwrap_or_else(|e| e.into_inner());
        let mut ticket_cell = Some(ticket);
        let (status, ctype, body, action) = handle_gate_exchange(
            &req,
            client_ip,
            &cfg,
            &dir,
            &mut totp_guard,
            cur_state,
            now,
            |login, pass| Ok(verify_shadow_password(login, pass, now)),
        );
        // counted by the whole answer: a right password with a wrong 6-digit code is a failure too,
        // so the code cannot be guessed without limit once the password is known; the page's own
        // button (POST /) counts as the client's /login does
        if tried {
            if let Some(t) = ticket_cell.as_mut() {
                if action == Some(true) {
                    shared.guard.logged_in(t);
                } else {
                    shared.guard.failed(t, now);
                }
            }
        }
        if action == Some(true) {
            shared.save_totp_used(&totp_guard);
        }
        drop(totp_guard);

        if let Some(unlock) = action {
            if let Some(dev) = cfg.devices.iter().find(|d| d.ip == client_ip) {
                let mut eng = shared.engine.lock().unwrap_or_else(|e| e.into_inner());
                if unlock {
                    eng.unlock_device(&dev.name, &dev.user, now);
                    shared.log_line(&format!(
                        "ลงชื่อผ่าน {} อุปกรณ์ {} ({})",
                        dev.user,
                        dev.name,
                        format_ipv4(client_ip)
                    ));
                } else {
                    eng.lock_device(&dev.name);
                    shared.log_line(&format!(
                        "ล็อกทางเข้า {} อุปกรณ์ {} ({})",
                        dev.user,
                        dev.name,
                        format_ipv4(client_ip)
                    ));
                }
            }
        } else if tried {
            shared.log_line(&format!("ลงชื่อไม่ผ่านจาก {}", format_ipv4(client_ip)));
        }
        let _ = write_http_response(&mut tls, status, ctype, &body);
    }
    let _ = tls.close();
}

/// Runs the Phai VPN Server daemon (`phai-vpn serve`).
pub fn serve(conf_path: &str, iface: &str) -> Result<(), String> {
    STOP.store(false, Ordering::SeqCst);
    install_signals();

    let who = phai_sys::account::system_user(USER, "/var/empty")?;
    phai_sys::account::own_dir(RUN_DIR, who, 0o755).map_err(|e| format!("{RUN_DIR}: {e}"))?;
    phai_sys::account::own_dir(STATE_DIR, who, 0o700).map_err(|e| format!("{STATE_DIR}: {e}"))?;
    phai_sys::account::own_dir(LOG_DIR, who, 0o750).map_err(|e| format!("{LOG_DIR}: {e}"))?;

    let raw_conf = std::fs::read_to_string(conf_path).unwrap_or_default();
    let (cfg, init_reason) = match VpnConfig::parse(&raw_conf) {
        Ok(c) => (c, None),
        Err(e) => (VpnConfig::default(), Some(format!("{conf_path}: {e}"))),
    };
    if Path::new(conf_path).exists() {
        let _ = std::os::unix::fs::lchown(conf_path, Some(0), Some(who.1));
    }

    let (server_priv, server_pub) = load_or_create_server_key(Some(who.1))?;
    let cookie_secret = urandom_32()?;
    let mut random = Random::open()?;
    let (tls_cfg, gate_cert) = load_or_make_gate_tls(cfg.subnet.addr, who.1)?;
    let tls_cfg = Arc::new(tls_cfg);
    if Path::new(TOTP_PATH).exists() {
        let _ = std::os::unix::fs::lchown(TOTP_PATH, Some(0), Some(who.1));
    }

    // the office's own LANs first: a branch's LAN that overlaps one of them gets no route through the
    // tunnel (the office's own route stays; routes are only added, never replaced), and says why
    let read_lans = || parse_proc_net_route(&std::fs::read_to_string("/proc/net/route").unwrap_or_default());
    let mut office_lans = read_lans();
    let mut branch_routes: Vec<Ipv4Net> = Vec::new();
    let mut overlapping: Vec<String> = Vec::new();
    for d in &cfg.devices {
        if let Some(lan) = d.lan {
            if office_lans.iter().any(|o| o.overlaps(lan)) {
                overlapping.push(format!("{} ({lan})", d.name));
            } else {
                branch_routes.push(lan);
            }
        }
    }
    let init_reason = match (init_reason, overlapping.is_empty()) {
        (r, true) => r,
        (None, false) => Some(format!("เครือข่ายสาขาซ้อนกับ LAN ของออฟฟิศ ไม่ได้ส่งผ่านท่อ: {}", overlapping.join(", "))),
        (Some(r), false) => Some(format!("{r}; เครือข่ายสาขาซ้อนกับ LAN ของออฟฟิศ: {}", overlapping.join(", "))),
    };
    // Open /dev/net/tun, assign subnet IP + MTU + branch LAN routes via NETLINK_ROUTE
    let tun = TunDevice::create(iface)?;
    configure_tun_network(tun.ifindex, DEFAULT_MTU, cfg.subnet, &branch_routes)?;
    if cfg.reach == Reach::OfficeLan {
        let _ = std::fs::write("/proc/sys/net/ipv4/ip_forward", "1\n");
    }

    let udp = UdpSocket::bind(("0.0.0.0", cfg.port))
        .map_err(|e| format!("UDP port {}: {e}", cfg.port))?;
    udp.set_nonblocking(true).map_err(|e| format!("UDP nonblocking: {e}"))?;

    let gate_ip = Ipv4Addr::from(cfg.subnet.addr);
    let gate_listener = TcpListener::bind((gate_ip, GATE_PORT))
        .map_err(|e| format!("gate {gate_ip}:{GATE_PORT}: {e}"))?;
    bind_socket_to_device(gate_listener.as_raw_fd(), iface)?;

    // Drop root and every Linux capability BEFORE spawning threads or receiving any network packet!
    drop_privileges(who)?;

    let (now, _) = now_unix();
    let dir = DirectoryUsers::read(
        &std::fs::read_to_string("/etc/passwd").unwrap_or_default(),
        &std::fs::read_to_string("/etc/group").unwrap_or_default(),
        std::fs::read_to_string("/etc/shadow").ok().as_deref(),
        &cfg.allow_groups,
        now / 86400,
    );
    let totp = load_totp_with_used();
    let engine = VpnEngine::new(
        server_priv,
        cookie_secret,
        cfg.clone(),
        office_lans.clone(),
        dir.allowed.clone(),
        now,
    );

    write_status_files(&cfg, &server_pub, init_reason.as_deref(), &engine.statuses(now));

    let shared = Arc::new(SharedServer {
        engine: Mutex::new(engine),
        cfg: Mutex::new(cfg),
        dir: Mutex::new(dir),
        totp: Mutex::new(totp),
        tls: Mutex::new(tls_cfg),
        guard: Guard::new(),
        active_gate: AtomicUsize::new(0),
        log: Mutex::new(None),
    });
    shared.log_line(&format!("เริ่มทำงานบน {iface} พอร์ต UDP {}", shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).port));
    // what cannot change without starting again (after the drop it has no right to): a reload that
    // changes it is said in the status, not taken as done
    let started = {
        let c = shared.cfg.lock().unwrap_or_else(|e| e.into_inner());
        (c.port, c.subnet, c.devices.iter().filter_map(|d| d.lan).collect::<Vec<_>>())
    };

    // Spawn inside-tunnel TLS 1.3 login gate listener
    {
        let sh = shared.clone();
        let _ = gate_listener.set_nonblocking(true);
        std::thread::Builder::new()
            .name("vpn-gate".into())
            .stack_size(256 << 10)
            .spawn(move || {
                while !STOP.load(Ordering::SeqCst) {
                    match gate_listener.accept() {
                        Ok((stream, peer)) => {
                            let _ = stream.set_nonblocking(false);
                            if sh.active_gate.load(Ordering::SeqCst) >= MAX_GATE_CONNECTIONS {
                                let _ = stream.shutdown(Shutdown::Both);
                                continue;
                            }
                            sh.active_gate.fetch_add(1, Ordering::SeqCst);
                            let sh_conn = sh.clone();
                            let spawned = std::thread::Builder::new()
                                .name("vpn-login".into())
                                .stack_size(256 << 10)
                                .spawn(move || {
                                    serve_gate_client(stream, peer, sh_conn.clone());
                                    sh_conn.active_gate.fetch_sub(1, Ordering::SeqCst);
                                });
                            if spawned.is_err() {
                                sh.active_gate.fetch_sub(1, Ordering::SeqCst);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(100)),
                    }
                }
            })
            .map_err(|e| format!("spawn gate thread: {e}"))?;
    }

    let watched = [conf_path, "/etc/passwd", "/etc/group", "/etc/shadow", TOTP_PATH];
    let mtimes = |paths: &[&str]| -> Vec<Option<SystemTime>> {
        paths.iter().map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).collect()
    };
    let mut last_seen = mtimes(&watched);
    let mut last_watch = now;
    let mut last_dir = now;
    let mut last_tick = now;
    let mut reason_state = init_reason;

    let mut udp_buf = [0u8; 2048];
    let mut tun_buf = [0u8; 2048];
    let mut said: std::collections::HashMap<String, u64> = std::collections::HashMap::new();

    while !STOP.load(Ordering::SeqCst) {
        let mut fds = [
            PollFd { fd: udp.as_raw_fd(), events: POLLIN, revents: 0 },
            PollFd { fd: tun.raw_fd(), events: POLLIN, revents: 0 },
        ];
        if let Err(e) = wait(&mut fds, &udp) {
            shared.log_line(&format!("หยุด: {e}"));
            let _ = std::fs::remove_file(STATUS_PATH);
            let _ = std::fs::remove_file(PEERS_PATH);
            return Err(e);
        }
        let (now_s, _) = now_unix();

        if (fds[0].revents & POLLIN) != 0 {
            for _ in 0..BUDGET {
                let Ok((n, from)) = udp.recv_from(&mut udp_buf) else { break };
                let ep = endpoint_to_bytes(from);
                let rnd = if udp_buf.first() == Some(&1) {
                    match random.take() {
                        Some(r) => r,
                        None => continue,
                    }
                } else {
                    [0u8; 32]
                };
                let outcome = shared
                    .engine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .handle_udp(&udp_buf[..n], &ep, now_s, &rnd);
                match outcome {
                    UdpOutcome::Reply(reply) => {
                        let _ = udp.send_to(&reply, from);
                    }
                    UdpOutcome::ForwardToTun { packet, .. } => {
                        let _ = tun.write_packet(&packet);
                    }
                    // a handshake turned away is said in the log (once a minute for each reason), so
                    // the keeper sees why a device does not connect; a flood writes nothing more
                    UdpOutcome::Dropped(reason) if udp_buf.first() == Some(&1) => {
                        let why = format!("{reason:?}");
                        if said.get(&why).is_none_or(|t| now_s.saturating_sub(*t) >= 60) {
                            said.insert(why.clone(), now_s);
                            if said.len() > 64 {
                                said.retain(|_, t| now_s.saturating_sub(*t) < 60);
                            }
                            shared.log_line(&format!("ไม่รับการเชื่อมต่อจาก {}: {why}", from.ip()));
                        }
                    }
                    UdpOutcome::Keepalive { .. } | UdpOutcome::Dropped(_) => {}
                }
            }
        }

        if (fds[1].revents & POLLIN) != 0 {
            for _ in 0..BUDGET {
                let Ok(n) = tun.read_packet(&mut tun_buf) else { break };
                if n == 0 {
                    break;
                }
                let out = shared
                    .engine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .encapsulate_from_tun(&tun_buf[..n], now_s);
                if let Some((ep, wire_pkt)) = out {
                    if let Some(addr) = bytes_to_endpoint(&ep) {
                        let _ = udp.send_to(&wire_pkt, addr);
                    }
                }
            }
        }

        if now_s != last_tick {
            if let Some(entropy) = random.take() {
                last_tick = now_s;
                let mut eng = shared.engine.lock().unwrap_or_else(|e| e.into_inner());
                eng.tick(now_s, &entropy);
            }
        }

        if now_s.saturating_sub(last_watch) >= 2 {
            last_watch = now_s;
            // a card that came up after this service (DHCP answered late, a cable put in) is the office's too
            let lans = read_lans();
            if lans != office_lans {
                shared.engine.lock().unwrap_or_else(|e| e.into_inner()).set_office_lans(lans.clone());
                let branches: Vec<Ipv4Net> = shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).devices.iter().filter_map(|d| d.lan).collect();
                for b in branches.iter().filter(|b| lans.iter().any(|l| l.overlaps(**b)) && !office_lans.iter().any(|l| l.overlaps(**b))) {
                    shared.log_line(&format!("เครือข่ายสาขา {b} ซ้อนกับ LAN ของออฟฟิศที่เพิ่งต่อ ต้องเริ่ม phai-vpn ใหม่"));
                }
                office_lans = lans;
            }
            let cur_seen = mtimes(&watched);
            // read again when a file changed, and once a minute anyway: an account's expiry day
            // comes without any file changing
            if cur_seen != last_seen || now_s.saturating_sub(last_dir) >= 60 {
                last_seen = cur_seen;
                last_dir = now_s;
                if Path::new(conf_path).exists() {
                    match std::fs::read_to_string(conf_path)
                        .map_err(|e| e.to_string())
                        .and_then(|t| VpnConfig::parse(&t).map_err(|e| e.to_string()))
                    {
                        Ok(new_cfg) => {
                            let now_has = (new_cfg.port, new_cfg.subnet, new_cfg.devices.iter().filter_map(|d| d.lan).collect::<Vec<_>>());
                            reason_state = (now_has != started).then(|| "ตั้งค่าพอร์ต ช่วงที่อยู่ หรือเครือข่ายสาขาใหม่แล้ว ต้องเริ่ม phai-vpn ใหม่จึงจะใช้".to_string());
                            *shared.cfg.lock().unwrap_or_else(|e| e.into_inner()) = new_cfg.clone();
                            shared
                                .engine
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .reload_config(new_cfg);
                        }
                        Err(e) => {
                            reason_state = Some(format!("{conf_path}: {e}"));
                        }
                    }
                }
                let cur_cfg = shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let new_dir = DirectoryUsers::read(
                    &std::fs::read_to_string("/etc/passwd").unwrap_or_default(),
                    &std::fs::read_to_string("/etc/group").unwrap_or_default(),
                    std::fs::read_to_string("/etc/shadow").ok().as_deref(),
                    &cur_cfg.allow_groups,
                    now_s / 86400,
                );
                // a password changed: that person's open devices are locked, so the old one opens nothing
                let changed = new_dir.password_changed(&shared.dir.lock().unwrap_or_else(|e| e.into_inner()));
                {
                    let mut eng = shared.engine.lock().unwrap_or_else(|e| e.into_inner());
                    eng.set_allowed_users(new_dir.allowed.clone());
                    for login in &changed {
                        let n = eng.lock_user(login);
                        if n > 0 {
                            shared.log_line(&format!("{login} เปลี่ยนรหัสผ่านแล้ว: ล็อกทางเข้าอุปกรณ์ {n} เครื่อง ให้ลงชื่อใหม่"));
                        }
                    }
                }
                *shared.dir.lock().unwrap_or_else(|e| e.into_inner()) = new_dir;
                *shared.totp.lock().unwrap_or_else(|e| e.into_inner()) = load_totp_with_used();
            }
            let cur_cfg = shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let peers = shared.engine.lock().unwrap_or_else(|e| e.into_inner()).statuses(now_s);
            write_status_files(&cur_cfg, &server_pub, reason_state.as_deref(), &peers);
            // the gate's certificate near its end: the service ends and phai-init starts it again as
            // root, which makes a new one from the same authority; while devices are connected only
            // in its last days, so nobody is cut off for it before then
            let connected = peers.iter().filter(|p| p.connected).count();
            if restart_for_cert(gate_cert, now_s as i64, connected) {
                shared.log_line("ใบรับรองของหน้าลงชื่อใกล้หมดอายุ: เริ่ม phai-vpn ใหม่เพื่อทำใบใหม่");
                STOP.store(true, Ordering::SeqCst);
            }
        }
    }

    let _ = std::fs::remove_file(STATUS_PATH);
    let _ = std::fs::remove_file(PEERS_PATH);
    shared.log_line("หยุดทำงาน");
    Ok(())
}

/// Runs the Phai VPN Client daemon (`phai-vpn connect CLIENT_CONF`).
pub fn connect(client_conf_path: &str, iface: &str) -> Result<(), String> {
    STOP.store(false, Ordering::SeqCst);
    install_signals();

    let text = std::fs::read_to_string(client_conf_path)
        .map_err(|e| format!("{client_conf_path}: {e}"))?;
    let cfg = ClientConfig::parse(&text).map_err(|e| format!("{client_conf_path}: {e}"))?;
    if cfg.endpoint.is_empty() {
        return Err(format!("{client_conf_path}: Endpoint is required to connect"));
    }
    let remote_addr = cfg
        .endpoint
        .to_socket_addrs()
        .map_err(|e| format!("Endpoint {}: {e}", cfg.endpoint))?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| format!("Endpoint {} resolved to no IPv4 address", cfg.endpoint))?;

    let who = phai_sys::account::system_user(USER, "/var/empty")?;
    let mut random = Random::open()?;
    let tun = TunDevice::create(iface)?;
    let routes = tunnel_routes(&cfg.allowed_ips);
    // the VPN's own server reached through the machine's old gateway when the tunnel would cover it,
    // so the tunnel's packets never go into the tunnel; taken away again on the way out
    let server_ip = match remote_addr.ip() {
        IpAddr::V4(v) => v.octets(),
        IpAddr::V6(_) => [0; 4],
    };
    let mut server_route: Option<(u32, Ipv4Net, Option<[u8; 4]>)> = None;
    let proc_route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    if let Some((dev, gw)) = crate::rtnetlink::server_route(server_ip, &routes, &connected_routes(&proc_route), default_gateway(&proc_route))? {
        let name: Vec<u8> = dev.bytes().chain([0]).collect();
        // SAFETY: `name` is a NUL-terminated interface name.
        let index = unsafe { if_nametoindex(name.as_ptr() as *const c_char) };
        let host = Ipv4Net { addr: server_ip, prefix: 32 };
        send_rtnetlink(&build_route_ipv4(100, true, index, host, gw), 100, true)?;
        server_route = Some((index, host, gw));
    }
    configure_tun_network(tun.ifindex, cfg.mtu, cfg.address, &routes)?;

    let udp = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("UDP socket: {e}"))?;
    udp.connect(remote_addr).map_err(|e| format!("UDP connect {remote_addr}: {e}"))?;
    udp.set_nonblocking(true).map_err(|e| format!("UDP nonblocking: {e}"))?;

    // no capabilities, no groups; CAP_NET_ADMIN (12) only while there is a server route to take away
    let keep: &[u32] = if server_route.is_some() { &[12] } else { &[] };
    phai_sys::account::drop_to(who, keep)?;

    let (now_s, nanos) = now_unix();
    let mut tunnel = ClientTunnel::new(cfg, now_s);
    if let Some(init) = tunnel.initiate(now_s, nanos, &random.take().ok_or("/dev/urandom cannot be read")?) {
        let _ = udp.send(&init);
    }

    let mut last_tick = now_s;
    let mut udp_buf = [0u8; 2048];
    let mut tun_buf = [0u8; 2048];

    while !STOP.load(Ordering::SeqCst) {
        let mut fds = [
            PollFd { fd: udp.as_raw_fd(), events: POLLIN, revents: 0 },
            PollFd { fd: tun.raw_fd(), events: POLLIN, revents: 0 },
        ];
        if let Err(e) = wait(&mut fds, &udp) {
            take_server_route(server_route);
            return Err(e);
        }
        let (now_s, nanos) = now_unix();

        if (fds[0].revents & POLLIN) != 0 {
            for _ in 0..BUDGET {
                let Ok(n) = udp.recv(&mut udp_buf) else { break };
                let rnd = if udp_buf.first() == Some(&3) {
                    match random.take() {
                        Some(r) => r,
                        None => continue,
                    }
                } else {
                    [0u8; 32]
                };
                let (replies, inner_pkts) = tunnel.handle_udp(&udp_buf[..n], now_s, nanos, &rnd);
                for r in replies {
                    let _ = udp.send(&r);
                }
                for p in inner_pkts {
                    let _ = tun.write_packet(&p);
                }
            }
        }

        if (fds[1].revents & POLLIN) != 0 {
            for _ in 0..BUDGET {
                let Ok(n) = tun.read_packet(&mut tun_buf) else { break };
                if n == 0 {
                    break;
                }
                let Some(rnd) = random.take() else { continue };
                for pkt in tunnel.send_from_tun(&tun_buf[..n], now_s, nanos, &rnd) {
                    let _ = udp.send(&pkt);
                }
            }
        }

        if now_s != last_tick {
            if let Some(rnd) = random.take() {
                last_tick = now_s;
                for pkt in tunnel.tick(now_s, nanos, &rnd) {
                    let _ = udp.send(&pkt);
                }
            }
        }
    }
    take_server_route(server_route);
    Ok(())
}

/// Takes away the route to the VPN's server through the old gateway (the routes through the tunnel go
/// with the tunnel itself).
fn take_server_route(route: Option<(u32, Ipv4Net, Option<[u8; 4]>)>) {
    if let Some((index, host, gw)) = route {
        let _ = send_rtnetlink(&build_route_ipv4(101, false, index, host, gw), 101, false);
    }
}

/// Calls the inside-tunnel TLS 1.3 login gate (`POST /login` or `POST /logout`).
/// Password is read from `PHAI_VPN_PASSWORD` (never passed on the command line where `ps` sees it).
pub fn gate_cli(
    gate_addr: &str,
    ca_path: Option<&str>,
    logout: bool,
    user: Option<&str>,
    totp: Option<&str>,
) -> Result<(), String> {
    let verify = if let Some(p) = ca_path {
        let der = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
        let cert = phai_tls::cert::Cert::parse(&der)
            .ok_or_else(|| format!("{p}: not a DER X.509 certificate"))?;
        phai_tls::Verify::Roots(vec![cert])
    } else if let Ok(der) = std::fs::read(OFFICE_CA_CERT).or_else(|_| std::fs::read(LOCAL_GATE_CA))
    {
        let cert = phai_tls::cert::Cert::parse(&der)
            .ok_or("CA file is not a valid DER certificate")?;
        phai_tls::Verify::Roots(vec![cert])
    } else {
        return Err("no CA certificate found (pass --ca /path/to/ca.der)".into());
    };

    let host = gate_addr.split(':').next().unwrap_or("10.99.0.1");
    let tcp = TcpStream::connect_timeout(
        &gate_addr
            .to_socket_addrs()
            .map_err(|e| format!("{gate_addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("cannot resolve {gate_addr}"))?,
        Duration::from_secs(10),
    )
    .map_err(|e| format!("connect {gate_addr}: {e}"))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

    let mut tls = phai_tls::Tls::connect(tcp, host, verify)
        .map_err(|e| if format!("{e:?}").contains("UnexpectedEof") { format!("the gate at {gate_addr} closed the connection: too many tries from this device (wait 10 minutes), or it is restarting") } else { format!("TLS 1.3 to {gate_addr}: {e:?}") })?;

    let (path, body) = if logout {
        ("/logout", String::new())
    } else {
        let pass = std::env::var("PHAI_VPN_PASSWORD")
            .map_err(|_| "set PHAI_VPN_PASSWORD in the environment".to_string())?;
        let mut form = format!("password={}", url_encode(&pass));
        if let Some(u) = user {
            form.push_str(&format!("&user={}", url_encode(u)));
        }
        if let Some(code) = totp {
            form.push_str(&format!("&totp={}", url_encode(code)));
        }
        ("/login", form)
    };

    let req = format!(
        "POST {path} HTTP/1.1\r\n\
         Host: {gate_addr}\r\n\
         X-Phai-Client: 1\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {body}",
        body.len()
    );
    tls.write_all(req.as_bytes()).map_err(|e| format!("write: {e}"))?;
    tls.flush().map_err(|e| format!("flush: {e}"))?;

    let mut resp = String::new();
    let _ = tls.read_to_string(&mut resp);
    let _ = tls.close();

    let payload = resp.split("\r\n\r\n").nth(1).unwrap_or(&resp).trim();
    if payload.starts_with("OK ") {
        println!("{payload}");
        Ok(())
    } else {
        // the console speaks English (the Linux console cannot draw Thai): said by the answer's code,
        // the gate's own Thai words left to its page
        let code = resp.split_whitespace().nth(1).unwrap_or("");
        Err(match code {
            "401" => "sign-in refused: wrong password or 6-digit code".into(),
            "403" => "not allowed: this account or device may not use the VPN, or the user does not match the device".into(),
            "429" => "too many tries: wait a few minutes".into(),
            "" => "no answer from the gate".into(),
            other => format!("the gate answered {other}"),
        })
    }
}

/// Helper used by `phai-vpn add-device` and `phai-vpn totp` to read 32 random bytes.
pub fn os_random_32() -> Result<[u8; 32], String> {
    urandom_32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_go_to_bytes_and_back() {
        for a in ["203.0.113.9:51820", "[2001:db8::7]:443", "0.0.0.0:0"] {
            let addr: SocketAddr = a.parse().unwrap();
            let b = endpoint_to_bytes(addr);
            assert_eq!(b.len(), if addr.is_ipv4() { 6 } else { 18 });
            assert_eq!(bytes_to_endpoint(&b), Some(addr));
        }
        assert_eq!(bytes_to_endpoint(&[1, 2, 3]), None, "neither 6 nor 18 bytes");
        assert_eq!(bytes_to_endpoint(&[]), None);
    }

    /// The gate is restarted for a new certificate: its own a month before the end when nobody is
    /// connected, anyone's in the last two days or when ended; the office's never early.
    #[test]
    fn the_gate_restarts_for_its_certificate_only_when_it_must() {
        let day = 86400;
        let own = |left: i64| GateCert { not_before: 0, not_after: 1000 * day + left, local: true };
        let office = |left: i64| GateCert { local: false, ..own(left) };
        let now = 1000 * day;
        assert!(!restart_for_cert(own(31 * day), now, 0), "a month and a day left");
        assert!(restart_for_cert(own(29 * day), now, 0), "nobody connected");
        assert!(!restart_for_cert(own(29 * day), now, 3), "people connected wait");
        assert!(restart_for_cert(own(day), now, 3), "the last days do not wait");
        assert!(restart_for_cert(own(-day), now, 3), "ended");
        assert!(!restart_for_cert(office(10 * day), now, 0), "the office's keeper makes it again");
        assert!(restart_for_cert(office(day), now, 0));
        assert!(restart_for_cert(GateCert { not_before: now + day, ..own(400 * day) }, now, 0), "not begun: the clock moved");
    }

    /// The real kernel (root only; `cargo test -- --ignored` on the Server): TUNSETIFF makes the
    /// device, and every rtnetlink message phai-vpn sends is taken: up with its MTU, its address,
    /// a branch route, again with EEXIST allowed, and a removal; the device goes with its file.
    #[test]
    #[ignore]
    fn tun_and_rtnetlink_on_the_real_kernel() {
        let name = "phai-vt0";
        let tun = TunDevice::create(name).expect("tun (root, modprobe tun)");
        let addr = Ipv4Net { addr: [10, 250, 77, 1], prefix: 24 };
        let branch = Ipv4Net { addr: [10, 251, 77, 0], prefix: 24 };
        configure_tun_network(tun.ifindex, 1380, addr, &[branch]).expect("configure");
        let sys = |f: &str| std::fs::read_to_string(format!("/sys/class/net/{name}/{f}")).unwrap_or_default();
        assert_eq!(sys("mtu").trim(), "1380");
        assert_eq!(u32::from_str_radix(sys("flags").trim().trim_start_matches("0x"), 16).unwrap() & 1, 1, "IFF_UP");
        let routes = std::fs::read_to_string("/proc/net/route").unwrap();
        let mine: Vec<&str> = routes.lines().filter(|l| l.starts_with(name)).collect();
        // the connected route of the address and the branch's, both out through the device
        assert!(mine.iter().any(|l| l.split_whitespace().nth(1) == Some("004DFA0A")), "{routes}");
        assert!(mine.iter().any(|l| l.split_whitespace().nth(1) == Some("004DFB0A")), "{routes}");
        // the same route again: EXCL says EEXIST, which a reload allows; never replaced
        assert!(send_rtnetlink(&build_newroute_ipv4(9, tun.ifindex, branch), 9, true).is_ok());
        assert!(send_rtnetlink(&build_newroute_ipv4(10, tun.ifindex, branch), 10, false).is_err());
        // a host route through a gateway on the device's network, then taken away
        let host = Ipv4Net { addr: [203, 0, 113, 9], prefix: 32 };
        send_rtnetlink(&build_route_ipv4(11, true, tun.ifindex, host, Some([10, 250, 77, 2])), 11, false).expect("gateway route");
        assert!(std::fs::read_to_string("/proc/net/route").unwrap().contains("097100CB"));
        take_server_route(Some((tun.ifindex, host, Some([10, 250, 77, 2]))));
        assert!(!std::fs::read_to_string("/proc/net/route").unwrap().contains("097100CB"));
        drop(tun);
        assert!(!Path::new(&format!("/sys/class/net/{name}")).exists(), "the device goes with its file");
    }
}
