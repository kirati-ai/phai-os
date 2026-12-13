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
use crate::conf::{decode_key, encode_key, format_ipv4, AuthMode, Ipv4Net, Reach, VpnConfig};
use crate::engine::{AuthState, PeerStatus, UdpOutcome, VpnEngine};
use crate::gate::{
    handle_gate_exchange, read_gate_request, url_encode, write_http_response, DirectoryUsers,
    TotpStore,
};
use crate::rtnetlink::{
    build_newaddr_ipv4, build_newlink_up_mtu, build_newroute_ipv4, parse_nl_errors,
    parse_proc_net_route, NETLINK_ROUTE,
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
pub const LOG_PATH: &str = "/var/log/phai-vpn.log";
const LOG_MAX: u64 = 1 << 20;

const OFFICE_TLS_CERT: &str = "/etc/phai/tls/vpn.der";
const OFFICE_TLS_KEY: &str = "/etc/phai/tls/vpn.key";
const OFFICE_CA_CERT: &str = "/etc/phai/tls/ca.der";
const OFFICE_CA_KEY: &str = "/etc/phai/tls/ca.key";
const LOCAL_GATE_CERT: &str = "/etc/phai/vpn/gate.der";
const LOCAL_GATE_KEY: &str = "/etc/phai/vpn/gate.key";
const LOCAL_GATE_CA: &str = "/etc/phai/vpn/gate-ca.der";

const MAX_GATE_CONNECTIONS: usize = 16;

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
    fn prctl(option: i32, ...) -> i32;
    fn capset(h: *mut CapHeader, d: *const CapData) -> i32;
    fn setgroups(n: usize, list: *const u32) -> i32;
    fn setgid(gid: u32) -> i32;
    fn setuid(uid: u32) -> i32;
    fn geteuid() -> u32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct CapHeader {
    version: u32,
    pid: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

const POLLIN: i16 = 0x0001;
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

/// Drops from `root` to `(uid, gid)` with zero capabilities (`CapEff = CapPrm = CapBnd = 0`) and
/// `NoNewPrivs = 1`, keeping at most the `shadow` supplementary group when `need_shadow` is true.
/// Verified against `/proc/self/status` before any worker thread is spawned.
fn drop_privileges(who: (u32, u32), need_shadow: bool) -> Result<(), String> {
    let shadow_gid = if need_shadow { group_gid("shadow") } else { None };
    let Some(sgid) = shadow_gid else {
        return phai_sys::account::drop_to(who, &[]);
    };

    const PR_SET_KEEPCAPS: i32 = 8;
    const PR_CAPBSET_DROP: i32 = 24;
    const PR_SET_NO_NEW_PRIVS: i32 = 38;
    const VERSION_3: u32 = 0x2008_0522;

    // SAFETY: plain `geteuid(2)` check.
    if unsafe { geteuid() } != 0 {
        return Err("phai-vpn must start as root to open /dev/net/tun and drop privileges".into());
    }
    let before = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| phai_sys::account::parse_status(&t))
        .ok_or("/proc/self/status cannot be read")?;
    if before.threads != 1 {
        return Err(format!("refusing to drop privileges with {} threads", before.threads));
    }
    let last_cap: u32 = std::fs::read_to_string("/proc/sys/kernel/cap_last_cap")
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(40)
        .min(63);
    let groups = [sgid];

    // SAFETY: single-threaded process dropping every capability, setting supplementary group
    // `[sgid]`, switching gid and uid, clearing permitted/effective/inheritable caps, and enabling
    // `PR_SET_NO_NEW_PRIVS`.
    unsafe {
        for cap in 0..=last_cap {
            if prctl(
                PR_CAPBSET_DROP,
                cap as std::ffi::c_ulong,
                0 as std::ffi::c_ulong,
                0 as std::ffi::c_ulong,
                0 as std::ffi::c_ulong,
            ) != 0
            {
                return Err(format!("PR_CAPBSET_DROP({cap}): {}", io::Error::last_os_error()));
            }
        }
        if setgroups(groups.len(), groups.as_ptr()) != 0
            || setgid(who.1) != 0
            || setuid(who.0) != 0
        {
            return Err(format!("setgroups/setgid/setuid: {}", io::Error::last_os_error()));
        }
        let data = [
            CapData { effective: 0, permitted: 0, inheritable: 0 },
            CapData { effective: 0, permitted: 0, inheritable: 0 },
        ];
        let mut hdr = CapHeader { version: VERSION_3, pid: 0 };
        if capset(&mut hdr, data.as_ptr()) != 0 {
            return Err(format!("capset: {}", io::Error::last_os_error()));
        }
        let _ = prctl(
            PR_SET_KEEPCAPS,
            0 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
        );
        if prctl(
            PR_SET_NO_NEW_PRIVS,
            1 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
            0 as std::ffi::c_ulong,
        ) != 0
        {
            return Err(format!("PR_SET_NO_NEW_PRIVS: {}", io::Error::last_os_error()));
        }
        if setuid(0) == 0 {
            return Err("setuid(0) still succeeded after drop".into());
        }
    }

    let mut after = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| phai_sys::account::parse_status(&t))
        .ok_or("/proc/self/status cannot be read after drop")?;
    if after.groups != vec![sgid] {
        return Err(format!("unexpected groups {:?} after drop", after.groups));
    }
    after.groups.clear();
    let wrong = phai_sys::account::check(&after, who, 0, last_cap);
    if !wrong.is_empty() {
        return Err(format!("privilege verification failed: {}", wrong.join("; ")));
    }
    Ok(())
}

pub fn load_or_create_server_key(who_gid: Option<u32>) -> Result<([u8; 32], [u8; 32]), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(KEY_DIR).map_err(|e| format!("{KEY_DIR}: {e}"))?;
    if let Ok(text) = std::fs::read_to_string(SERVER_KEY_PATH) {
        let priv_key = decode_key(text.trim())
            .ok_or_else(|| format!("{SERVER_KEY_PATH}: invalid base64 private key"))?;
        let pub_key = x25519::public(&priv_key);
        return Ok((priv_key, pub_key));
    }
    let priv_key = urandom_32()?;
    let pub_key = x25519::public(&priv_key);
    std::fs::write(SERVER_KEY_PATH, format!("{}\n", encode_key(&priv_key)))
        .map_err(|e| format!("{SERVER_KEY_PATH}: {e}"))?;
    let _ = std::fs::set_permissions(SERVER_KEY_PATH, std::fs::Permissions::from_mode(0o640));
    if let Some(gid) = who_gid {
        let _ = std::os::unix::fs::lchown(SERVER_KEY_PATH, Some(0), Some(gid));
    }
    std::fs::write(SERVER_PUB_PATH, format!("{}\n", encode_key(&pub_key)))
        .map_err(|e| format!("{SERVER_PUB_PATH}: {e}"))?;
    let _ = std::fs::set_permissions(SERVER_PUB_PATH, std::fs::Permissions::from_mode(0o644));
    Ok((priv_key, pub_key))
}

fn load_or_make_gate_tls(
    server_ip: [u8; 4],
    who_gid: u32,
) -> Result<phai_tls::server::ServerConfig, String> {
    use std::os::unix::fs::PermissionsExt;
    let try_pair = |cert_p: &str, key_p: &str, ca_p: &str| -> Option<phai_tls::server::ServerConfig> {
        let cert = std::fs::read(cert_p).ok()?;
        let key_bytes = std::fs::read(key_p).ok()?;
        let key: [u8; 32] = key_bytes.as_slice().try_into().ok()?;
        let parsed = phai_tls::cert::Cert::parse(&cert)?;
        let pub_pt = phai_crypto::p256::public_key(&key)?;
        if !matches!(&parsed.key, phai_tls::cert::Key::P256(k) if k[..] == pub_pt[..]) {
            return None;
        }
        let mut chain = vec![cert];
        if let Ok(ca) = std::fs::read(ca_p) {
            chain.push(ca);
        }
        Some(phai_tls::server::ServerConfig { chain, key, alpn: vec!["http/1.1".into()] })
    };

    if let Some(cfg) = try_pair(OFFICE_TLS_CERT, OFFICE_TLS_KEY, OFFICE_CA_CERT) {
        return Ok(cfg);
    }
    if let Some(cfg) = try_pair(LOCAL_GATE_CERT, LOCAL_GATE_KEY, LOCAL_GATE_CA) {
        return Ok(cfg);
    }

    let now = now_unix().0 as i64;
    let (ca_der, ca_key, ca_cn) = if let (Ok(ca_der), Ok(ca_k)) =
        (std::fs::read(OFFICE_CA_CERT), std::fs::read(OFFICE_CA_KEY))
    {
        if let Ok(k32) = <[u8; 32]>::try_from(ca_k.as_slice()) {
            let host = std::fs::read_to_string("/etc/hostname").unwrap_or_else(|_| "phai".into());
            (ca_der, k32, format!("Phai Server CA {}", host.trim()))
        } else {
            let k = phai_tls::x509::key_from(urandom_32()?);
            let s: [u8; 16] = urandom_32()?[..16].try_into().unwrap();
            let ca = phai_tls::x509::make_ca("Phai VPN Gate CA", k, s, now)
                .ok_or("could not build gate CA")?;
            (ca.der, ca.key, "Phai VPN Gate CA".to_string())
        }
    } else {
        let k = phai_tls::x509::key_from(urandom_32()?);
        let s: [u8; 16] = urandom_32()?[..16].try_into().unwrap();
        let ca = phai_tls::x509::make_ca("Phai VPN Gate CA", k, s, now)
            .ok_or("could not build gate CA")?;
        (ca.der, ca.key, "Phai VPN Gate CA".to_string())
    };

    let srv_k = phai_tls::x509::key_from(urandom_32()?);
    let srv_serial: [u8; 16] = urandom_32()?[..16].try_into().unwrap();
    let names = vec!["vpn.home.arpa".to_string(), "vpn".to_string()];
    let ips = vec![IpAddr::V4(Ipv4Addr::from(server_ip))];
    let srv = phai_tls::x509::make_server(&ca_cn, &ca_key, srv_k, &names, &ips, srv_serial, now)
        .ok_or("could not sign gate server certificate")?;

    let _ = std::fs::write(LOCAL_GATE_CA, &ca_der);
    let _ = std::fs::set_permissions(LOCAL_GATE_CA, std::fs::Permissions::from_mode(0o644));
    std::fs::write(LOCAL_GATE_CERT, &srv.der).map_err(|e| format!("{LOCAL_GATE_CERT}: {e}"))?;
    let _ = std::fs::set_permissions(LOCAL_GATE_CERT, std::fs::Permissions::from_mode(0o644));
    std::fs::write(LOCAL_GATE_KEY, srv.key).map_err(|e| format!("{LOCAL_GATE_KEY}: {e}"))?;
    let _ = std::fs::set_permissions(LOCAL_GATE_KEY, std::fs::Permissions::from_mode(0o640));
    let _ = std::os::unix::fs::lchown(LOCAL_GATE_KEY, Some(0), Some(who_gid));

    Ok(phai_tls::server::ServerConfig {
        chain: vec![srv.der, ca_der],
        key: srv.key,
        alpn: vec!["http/1.1".into()],
    })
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
            *l = File::options().append(true).create(true).open(LOG_PATH).ok().map(|f| {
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
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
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

    if let Some(req) = read_gate_request(&mut tls) {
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
            |login, pass| {
                if verify_shadow_password(login, pass, now) {
                    if let Some(t) = ticket_cell.as_mut() {
                        shared.guard.logged_in(t);
                    }
                    Ok(true)
                } else {
                    if let Some(t) = ticket_cell.as_ref() {
                        shared.guard.failed(t, now);
                    }
                    Ok(false)
                }
            },
        );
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
        } else if req.method == "POST" && req.path == "/login" {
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
    {
        let _ = File::options()
            .append(true)
            .create(true)
            .mode(0o640)
            .custom_flags(0o400000 /* O_NOFOLLOW */)
            .open(LOG_PATH);
        let _ = std::os::unix::fs::lchown(LOG_PATH, Some(who.0), Some(who.1));
    }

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
    let tls_cfg = Arc::new(load_or_make_gate_tls(cfg.subnet.addr, who.1)?);
    if Path::new(TOTP_PATH).exists() {
        let _ = std::os::unix::fs::lchown(TOTP_PATH, Some(0), Some(who.1));
    }

    // Open /dev/net/tun, assign subnet IP + MTU + branch LAN routes via NETLINK_ROUTE
    let tun = TunDevice::create(iface)?;
    let branch_routes: Vec<Ipv4Net> = cfg.devices.iter().filter_map(|d| d.lan).collect();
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

    let office_lans = parse_proc_net_route(
        &std::fs::read_to_string("/proc/net/route").unwrap_or_default(),
    );

    // Drop root and every Linux capability BEFORE spawning threads or receiving any network packet!
    let need_shadow = cfg.auth != AuthMode::KeyOnly
        || cfg.devices.iter().any(|d| d.auth.is_some_and(|a| a != AuthMode::KeyOnly));
    drop_privileges(who, need_shadow)?;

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
        office_lans,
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
    shared.log_line(&format!("เริ่มทำงานบน {iface} พอร์ต UDP"));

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
    let mut last_tick = now;
    let mut reason_state = init_reason;

    let mut udp_buf = [0u8; 2048];
    let mut tun_buf = [0u8; 2048];

    while !STOP.load(Ordering::SeqCst) {
        let mut fds = [
            PollFd { fd: udp.as_raw_fd(), events: POLLIN, revents: 0 },
            PollFd { fd: tun.raw_fd(), events: POLLIN, revents: 0 },
        ];
        // SAFETY: `fds` has 2 valid `PollFd` entries owned in this scope.
        let _ = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, 500) };
        let (now_s, _) = now_unix();

        if (fds[0].revents & POLLIN) != 0 {
            while let Ok((n, from)) = udp.recv_from(&mut udp_buf) {
                let ep = endpoint_to_bytes(from);
                let rnd = if udp_buf.first() == Some(&1) {
                    urandom_32().unwrap_or([0; 32])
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
                    UdpOutcome::Keepalive { .. } | UdpOutcome::Dropped(_) => {}
                }
            }
        }

        if (fds[1].revents & POLLIN) != 0 {
            while let Ok(n) = tun.read_packet(&mut tun_buf) {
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
            last_tick = now_s;
            let entropy = urandom_32().unwrap_or([0; 32]);
            let mut eng = shared.engine.lock().unwrap_or_else(|e| e.into_inner());
            eng.tick(now_s, &entropy);
        }

        if now_s.saturating_sub(last_watch) >= 2 {
            last_watch = now_s;
            let cur_seen = mtimes(&watched);
            if cur_seen != last_seen {
                last_seen = cur_seen;
                if Path::new(conf_path).exists() {
                    match std::fs::read_to_string(conf_path)
                        .map_err(|e| e.to_string())
                        .and_then(|t| VpnConfig::parse(&t).map_err(|e| e.to_string()))
                    {
                        Ok(new_cfg) => {
                            reason_state = None;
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
                shared
                    .engine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_allowed_users(new_dir.allowed.clone());
                *shared.dir.lock().unwrap_or_else(|e| e.into_inner()) = new_dir;
                *shared.totp.lock().unwrap_or_else(|e| e.into_inner()) = load_totp_with_used();
            }
            let cur_cfg = shared.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let peers = shared.engine.lock().unwrap_or_else(|e| e.into_inner()).statuses(now_s);
            write_status_files(&cur_cfg, &server_pub, reason_state.as_deref(), &peers);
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
    let tun = TunDevice::create(iface)?;
    configure_tun_network(tun.ifindex, cfg.mtu, cfg.address, &cfg.allowed_ips)?;

    let udp = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("UDP socket: {e}"))?;
    udp.connect(remote_addr).map_err(|e| format!("UDP connect {remote_addr}: {e}"))?;
    udp.set_nonblocking(true).map_err(|e| format!("UDP nonblocking: {e}"))?;

    // Client needs zero capabilities and zero supplementary groups!
    phai_sys::account::drop_to(who, &[])?;

    let (now_s, nanos) = now_unix();
    let mut tunnel = ClientTunnel::new(cfg, now_s);
    if let Some(init) = tunnel.initiate(now_s, nanos, &urandom_32()?) {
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
        // SAFETY: `fds` holds 2 valid descriptors.
        let _ = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, 500) };
        let (now_s, nanos) = now_unix();

        if (fds[0].revents & POLLIN) != 0 {
            while let Ok(n) = udp.recv(&mut udp_buf) {
                let rnd = if udp_buf.first() == Some(&3) {
                    urandom_32().unwrap_or([0; 32])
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
            while let Ok(n) = tun.read_packet(&mut tun_buf) {
                if n == 0 {
                    break;
                }
                let rnd = urandom_32().unwrap_or([0; 32]);
                for pkt in tunnel.send_from_tun(&tun_buf[..n], now_s, nanos, &rnd) {
                    let _ = udp.send(&pkt);
                }
            }
        }

        if now_s != last_tick {
            last_tick = now_s;
            let rnd = urandom_32().unwrap_or([0; 32]);
            for pkt in tunnel.tick(now_s, nanos, &rnd) {
                let _ = udp.send(&pkt);
            }
        }
    }
    Ok(())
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
        .map_err(|e| format!("TLS 1.3 to {gate_addr}: {e:?}"))?;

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
        Err(payload.strip_prefix("ERR ").unwrap_or(payload).to_string())
    }
}

/// Helper used by `phai-vpn add-device` and `phai-vpn totp` to read 32 random bytes.
pub fn os_random_32() -> Result<[u8; 32], String> {
    urandom_32()
}
