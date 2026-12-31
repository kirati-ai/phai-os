//! `phai-dhcp`: Phai's DHCP client (docs/blueprint.md 2.8, ร2, in place of dhcpcd).
//!
//! - [`Message`]: the DHCP message of RFC 2131 (2, Figure 1) with the options of RFC 2132,
//!   option overload (2132 9.3) and classless static routes (RFC 3442).
//! - [`Client`]: the client's states of RFC 2131 4.4 (Figure 5: INIT, SELECTING, REQUESTING,
//!   BOUND, RENEWING, REBINDING, INIT-REBOOT, REBOOTING) as a pure machine: it is given the time
//!   and the messages that came, and says what to send and what to set. Tested anywhere.
//! - [`netlink`]: the rtnetlink messages (RFC 3549, linux/rtnetlink.h) that put an address and
//!   routes on an interface, as bytes.
//! - [`net`] (Linux): the socket on port 68, netlink, the interface's state, /etc/resolv.conf.
//! - [`server`]: the server's side (RFC 2131 4.3), Phai Server's แจกที่อยู่ IP role (blueprint 7.1
//!   decision 50): its settings, the pool, the leases kept in a file, as a pure machine like the client.

pub mod client;
pub mod ip;
pub mod netlink {
    //! Re-exports the shared rtnetlink client from `phai_netlink`.
    pub use phai_netlink::client::{ack, add_addr, del_addr, link_up, route};
    pub use phai_netlink::{NLMSG_ERROR, NLM_F_ACK, NLM_F_CREATE, NLM_F_REPLACE, NLM_F_REQUEST, RTM_NEWADDR};
}
pub mod server;
#[cfg(target_os = "linux")]
pub mod net;

pub use client::{Action, Client, Lease, State};

use std::net::Ipv4Addr;

pub const SERVER_PORT: u16 = 67;

/// The server role's own user: `phai-dhcp serve` becomes it at start (it makes it when it is not
/// there, phai_sys::account), keeping CAP_NET_BIND_SERVICE (port 67 is bound again whenever the
/// settings or the LAN's address change) and CAP_NET_RAW (its answers to a client with no address
/// yet, the look for other servers and the ARP checks go through packet sockets).
pub const SERVER_USER: &str = "phai-dhcp";
/// The server's folders, its user's: its status and the names for the DNS role (run), its leases
/// (state). The client's lease files stay root's in /var/lib/phai-dhcp, beside `server/`.
pub const SERVER_RUN: &str = "/run/phai-dhcp-server";
pub const SERVER_STATUS: &str = "/run/phai-dhcp-server/status";
pub const SERVER_NAMES: &str = "/run/phai-dhcp-server/names";
pub const SERVER_STATE: &str = "/var/lib/phai-dhcp/server";
pub const SERVER_LEASES: &str = "/var/lib/phai-dhcp/server/leases";
pub const SERVER_JOURNAL: &str = "/var/lib/phai-dhcp/server/journal";
pub const CLIENT_PORT: u16 = 68;
/// RFC 2131 3: the "magic cookie" that starts the options (RFC 2132 2).
pub const COOKIE: [u8; 4] = [99, 130, 83, 99];

/// Message types (option 53, RFC 2132 9.6).
pub const DISCOVER: u8 = 1;
pub const OFFER: u8 = 2;
pub const REQUEST: u8 = 3;
pub const DECLINE: u8 = 4;
pub const ACK: u8 = 5;
pub const NAK: u8 = 6;
pub const RELEASE: u8 = 7;
pub const INFORM: u8 = 8;

/// Options used here (RFC 2132; 121 is RFC 3442).
pub mod opt {
    pub const PAD: u8 = 0;
    pub const SUBNET_MASK: u8 = 1;
    pub const ROUTER: u8 = 3;
    pub const DNS: u8 = 6;
    pub const HOSTNAME: u8 = 12;
    pub const DOMAIN: u8 = 15;
    pub const BROADCAST: u8 = 28;
    pub const NTP: u8 = 42;
    pub const REQUESTED_IP: u8 = 50;
    pub const LEASE_TIME: u8 = 51;
    pub const OVERLOAD: u8 = 52;
    pub const MESSAGE_TYPE: u8 = 53;
    pub const SERVER_ID: u8 = 54;
    pub const PARAMS: u8 = 55;
    pub const MESSAGE: u8 = 56;
    pub const MAX_SIZE: u8 = 57;
    pub const T1: u8 = 58;
    pub const T2: u8 = 59;
    pub const CLIENT_ID: u8 = 61;
    pub const CLASSLESS_ROUTES: u8 = 121;
    pub const END: u8 = 255;
}

/// A DHCP message (RFC 2131 2, Figure 1). Options are kept in order as (code, data); an option
/// given more than once is joined into one, as RFC 3396 says.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// 1 BOOTREQUEST (from a client), 2 BOOTREPLY.
    pub op: u8,
    pub xid: u32,
    pub secs: u16,
    /// Bit 15: BROADCAST, the client cannot yet receive unicast (4.1).
    pub flags: u16,
    pub ciaddr: Ipv4Addr,
    pub yiaddr: Ipv4Addr,
    pub siaddr: Ipv4Addr,
    pub giaddr: Ipv4Addr,
    pub chaddr: [u8; 6],
    pub options: Vec<(u8, Vec<u8>)>,
}

pub const FLAG_BROADCAST: u16 = 0x8000;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Short,
    NoCookie,
    /// An option runs past the end.
    Truncated,
    /// Not Ethernet (htype 1, hlen 6).
    Hardware,
}

impl Message {
    pub fn new(op: u8, xid: u32, chaddr: [u8; 6]) -> Message {
        Message {
            op,
            xid,
            secs: 0,
            flags: 0,
            ciaddr: Ipv4Addr::UNSPECIFIED,
            yiaddr: Ipv4Addr::UNSPECIFIED,
            siaddr: Ipv4Addr::UNSPECIFIED,
            giaddr: Ipv4Addr::UNSPECIFIED,
            chaddr,
            options: Vec::new(),
        }
    }

    pub fn parse(b: &[u8]) -> Result<Message, Error> {
        if b.len() < 240 {
            return Err(Error::Short);
        }
        if b[1] != 1 || b[2] != 6 {
            return Err(Error::Hardware);
        }
        if b[236..240] != COOKIE {
            return Err(Error::NoCookie);
        }
        let ip = |i: usize| Ipv4Addr::new(b[i], b[i + 1], b[i + 2], b[i + 3]);
        let mut m = Message {
            op: b[0],
            xid: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            secs: u16::from_be_bytes([b[8], b[9]]),
            flags: u16::from_be_bytes([b[10], b[11]]),
            ciaddr: ip(12),
            yiaddr: ip(16),
            siaddr: ip(20),
            giaddr: ip(24),
            chaddr: [b[28], b[29], b[30], b[31], b[32], b[33]],
            options: Vec::new(),
        };
        read_options(&b[240..], &mut m.options)?;
        // Option overload (RFC 2132 9.3): more options in `file` (1), `sname` (2) or both (3).
        if let Some(o) = m.option(opt::OVERLOAD).and_then(|d| d.first().copied()) {
            if o & 1 != 0 {
                read_options(&b[108..236], &mut m.options)?;
            }
            if o & 2 != 0 {
                read_options(&b[44..108], &mut m.options)?;
            }
        }
        Ok(m)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![0u8; 240];
        b[0] = self.op;
        b[1] = 1; // Ethernet
        b[2] = 6;
        b[4..8].copy_from_slice(&self.xid.to_be_bytes());
        b[8..10].copy_from_slice(&self.secs.to_be_bytes());
        b[10..12].copy_from_slice(&self.flags.to_be_bytes());
        b[12..16].copy_from_slice(&self.ciaddr.octets());
        b[16..20].copy_from_slice(&self.yiaddr.octets());
        b[20..24].copy_from_slice(&self.siaddr.octets());
        b[24..28].copy_from_slice(&self.giaddr.octets());
        b[28..34].copy_from_slice(&self.chaddr);
        b[236..240].copy_from_slice(&COOKIE);
        for (code, data) in &self.options {
            // Longer than 255: split (RFC 3396).
            for chunk in data.chunks(255) {
                b.push(*code);
                b.push(chunk.len() as u8);
                b.extend_from_slice(chunk);
            }
            if data.is_empty() {
                b.extend_from_slice(&[*code, 0]);
            }
        }
        b.push(opt::END);
        // At least the BOOTP size, 300 bytes: some old relays and servers drop shorter ones (RFC 1542 2.1).
        if b.len() < 300 {
            b.resize(300, 0);
        }
        b
    }

    pub fn option(&self, code: u8) -> Option<&[u8]> {
        self.options.iter().find(|(c, _)| *c == code).map(|(_, d)| d.as_slice())
    }

    pub fn set(&mut self, code: u8, data: &[u8]) {
        self.options.retain(|(c, _)| *c != code);
        self.options.push((code, data.to_vec()));
    }

    pub fn kind(&self) -> Option<u8> {
        self.option(opt::MESSAGE_TYPE).and_then(|d| d.first().copied())
    }

    pub fn addr(&self, code: u8) -> Option<Ipv4Addr> {
        self.option(code).filter(|d| d.len() >= 4).map(|d| Ipv4Addr::new(d[0], d[1], d[2], d[3]))
    }

    pub fn addrs(&self, code: u8) -> Vec<Ipv4Addr> {
        self.option(code).map(|d| d.as_chunks::<4>().0.iter().map(|c| Ipv4Addr::from(*c)).collect()).unwrap_or_default()
    }

    pub fn secs_opt(&self, code: u8) -> Option<u32> {
        self.option(code).filter(|d| d.len() == 4).map(|d| u32::from_be_bytes([d[0], d[1], d[2], d[3]]))
    }

    pub fn text(&self, code: u8) -> Option<String> {
        self.option(code).map(|d| String::from_utf8_lossy(d).trim_end_matches('\0').to_string())
    }
}

fn read_options(b: &[u8], out: &mut Vec<(u8, Vec<u8>)>) -> Result<(), Error> {
    let mut i = 0;
    while i < b.len() {
        let code = b[i];
        if code == opt::PAD {
            i += 1;
            continue;
        }
        if code == opt::END {
            break;
        }
        let len = *b.get(i + 1).ok_or(Error::Truncated)? as usize;
        let data = b.get(i + 2..i + 2 + len).ok_or(Error::Truncated)?;
        match out.iter_mut().find(|(c, _)| *c == code) {
            Some((_, d)) => d.extend_from_slice(data), // RFC 3396: concatenated
            None => out.push((code, data.to_vec())),
        }
        i += 2 + len;
    }
    Ok(())
}

/// A route: destination, prefix length, gateway (0.0.0.0: on the link).
pub type Route = (Ipv4Addr, u8, Ipv4Addr);

/// Classless static routes (RFC 3442): a width, the destination's significant octets, a router.
pub fn classless_routes(d: &[u8]) -> Option<Vec<Route>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let width = d[i];
        if width > 32 {
            return None;
        }
        let n = (width as usize).div_ceil(8);
        let dst = d.get(i + 1..i + 1 + n)?;
        let gw = d.get(i + 1 + n..i + 5 + n)?;
        let mut o = [0u8; 4];
        o[..n].copy_from_slice(dst);
        out.push((Ipv4Addr::from(o), width, Ipv4Addr::new(gw[0], gw[1], gw[2], gw[3])));
        i += 5 + n;
    }
    Some(out)
}

/// The prefix length of a contiguous subnet mask; None for a mask with holes.
pub fn prefix_len(mask: Ipv4Addr) -> Option<u8> {
    let m = u32::from(mask);
    let n = m.leading_ones();
    (m.checked_shl(n).unwrap_or(0) == 0).then_some(n as u8)
}

/// The mask that belongs to an address with no option 1: its old class (RFC 2131 doesn't say;
/// clients use RFC 791's classes, as dhcpcd does).
pub fn class_prefix(a: Ipv4Addr) -> u8 {
    match a.octets()[0] {
        0..=127 => 8,
        128..=191 => 16,
        _ => 24,
    }
}

pub fn broadcast(a: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    let host = if prefix >= 32 { 0 } else { u32::MAX >> prefix };
    Ipv4Addr::from(u32::from(a) | host)
}

/// Tenths of a second `start` waits for the link to come up, by /etc/phai-release: a Desktop 1 s, anything else 4 s (a Server's
/// services are told the address it has).
pub fn grace(release: &str) -> u32 {
    if release.lines().any(|l| l.trim().replace('"', "") == "VARIANT_ID=desktop") { 10 } else { 40 }
}

#[cfg(test)]
mod tests;

/// A Unix time as `YYYY-MM-DDTHH:MM:SSZ`, for the logs.
pub fn stamp(t: u64) -> String {
    let (d, s) = (t / 86400, t % 86400);
    // Civil date from days (H. Hinnant's days_from_civil, inverted).
    let z = d as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// Is Phai's DHCP client keeping `iface`'s address: its pid file names a process that is alive
/// (a file left by one that died, or by an older client stopped another way, does not count).
pub fn client_running(iface: &str) -> bool {
    std::fs::read_to_string(format!("/run/phai-dhcp.{iface}.pid"))
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
        .is_some_and(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists())
}
