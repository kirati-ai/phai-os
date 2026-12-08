//! `phai-ntp`: Phai's clock (docs/blueprint.md 2.8, ร1, in place of chrony), from RFC 5905
//! (Network Time Protocol Version 4).
//!
//! - [`Packet`]: the NTP header (7.3), read and written.
//! - [`Stamp`]: NTP's 64-bit timestamp (6), and the arithmetic on it that stays right across
//!   the era change of 2036 (differences are taken modulo 2^64, as 6 says).
//! - [`Sample`]: one exchange's offset and delay (8), after the checks of 8 (bogus, kiss-o'-death).
//! - [`Filter`]: the clock filter (10): of the last eight samples, the one with the least delay.
//! - [`select`]: the intersection of 11.2.1 (Marzullo), so a wrong server is outvoted, then the
//!   survivors combined (11.2.3).
//! - [`answer`]: the server side (9.2, mode 3 in, mode 4 out), so a Phai Desktop in an office with
//!   no internet takes its time from the Phai Server.
//!
//! All of this is on bytes and numbers, tested anywhere; [`clock`] (Linux) steps and slews the
//! kernel's clock through `clock_settime` and `adjtimex` (the kernel's PLL, RFC 1589).

#[cfg(target_os = "linux")]
pub mod clock;
pub mod conf;

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The NTP port (RFC 5905 7.2).
pub const PORT: u16 = 123;
/// Seconds from 1900-01-01 (NTP's era 0) to 1970-01-01 (Unix's epoch).
pub const UNIX_OFFSET: u64 = 2_208_988_800;
/// A stratum of 16 means "not synchronized" (7.3).
pub const MAXSTRAT: u8 = 16;
/// The largest dispersion, 16 s (Figure 30, MAXDISP).
pub const MAXDISP: f64 = 16.0;
/// The step threshold, STEPT of RFC 5905's Figure 30 (0.128 s): an offset larger than this is
/// stepped, a smaller one slewed.
pub const STEP: f64 = 0.128;
/// Frequency tolerance, 15 PPM (Figure 30, PHI): how fast dispersion grows.
pub const PHI: f64 = 15e-6;

/// NTP's timestamp (RFC 5905 6): seconds since the era's start in the high 32 bits, a binary
/// fraction in the low 32.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp(pub u64);

impl Stamp {
    /// From a time since the Unix epoch. Era 1 starts in 2036; the high word simply wraps,
    /// and the differences below stay right (6: "the 64-bit timestamp format ... modulo 2^64").
    pub fn from_unix(d: Duration) -> Stamp {
        let secs = d.as_secs().wrapping_add(UNIX_OFFSET) & 0xffff_ffff;
        let frac = ((d.subsec_nanos() as u64) << 32) / 1_000_000_000;
        Stamp((secs << 32) | frac)
    }

    /// Now, from the system clock.
    pub fn now() -> Stamp {
        Stamp::from_unix(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default())
    }

    /// `self - earlier` in seconds, signed. Right as long as the two are within 68 years of each
    /// other, whatever era each is in (6).
    pub fn minus(self, earlier: Stamp) -> f64 {
        (self.0.wrapping_sub(earlier.0) as i64) as f64 / 4_294_967_296.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// NTP's short format (6): 16.16 seconds, for root delay and root dispersion.
pub fn short_to_secs(v: u32) -> f64 {
    v as f64 / 65536.0
}

pub fn secs_to_short(s: f64) -> u32 {
    (s.clamp(0.0, 65535.0) * 65536.0) as u32
}

/// The association modes of 7.3 that Phai uses.
pub const MODE_CLIENT: u8 = 3;
pub const MODE_SERVER: u8 = 4;

/// The NTP header (RFC 5905 7.3, Figure 8), 48 bytes. Extension fields and the MAC are not
/// used by Phai and are ignored when they come.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Packet {
    /// Leap indicator: 0 none, 1 last minute has 61 s, 2 has 59 s, 3 not synchronized.
    pub leap: u8,
    pub version: u8,
    pub mode: u8,
    pub stratum: u8,
    /// log2 seconds.
    pub poll: i8,
    /// log2 seconds.
    pub precision: i8,
    /// Short format.
    pub root_delay: u32,
    pub root_disp: u32,
    /// For stratum 1 four ASCII letters; above, the IPv4 address of the server's own server;
    /// for stratum 0 a kiss code (7.4).
    pub refid: [u8; 4],
    pub reference: Stamp,
    pub origin: Stamp,
    pub receive: Stamp,
    pub transmit: Stamp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Fewer than 48 bytes.
    Short,
    /// A version this program does not speak (1-4 are accepted, as 9.1 allows).
    Version(u8),
}

impl Packet {
    pub fn parse(b: &[u8]) -> Result<Packet, Error> {
        if b.len() < 48 {
            return Err(Error::Short);
        }
        let u32_at = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let u64_at = |i: usize| ((u32_at(i) as u64) << 32) | u32_at(i + 4) as u64;
        let version = (b[0] >> 3) & 7;
        if !(1..=4).contains(&version) {
            return Err(Error::Version(version));
        }
        Ok(Packet {
            leap: b[0] >> 6,
            version,
            mode: b[0] & 7,
            stratum: b[1],
            poll: b[2] as i8,
            precision: b[3] as i8,
            root_delay: u32_at(4),
            root_disp: u32_at(8),
            refid: [b[12], b[13], b[14], b[15]],
            reference: Stamp(u64_at(16)),
            origin: Stamp(u64_at(24)),
            receive: Stamp(u64_at(32)),
            transmit: Stamp(u64_at(40)),
        })
    }

    pub fn to_bytes(&self) -> [u8; 48] {
        let mut b = [0u8; 48];
        b[0] = (self.leap << 6) | ((self.version & 7) << 3) | (self.mode & 7);
        b[1] = self.stratum;
        b[2] = self.poll as u8;
        b[3] = self.precision as u8;
        b[4..8].copy_from_slice(&self.root_delay.to_be_bytes());
        b[8..12].copy_from_slice(&self.root_disp.to_be_bytes());
        b[12..16].copy_from_slice(&self.refid);
        b[16..24].copy_from_slice(&self.reference.0.to_be_bytes());
        b[24..32].copy_from_slice(&self.origin.0.to_be_bytes());
        b[32..40].copy_from_slice(&self.receive.0.to_be_bytes());
        b[40..48].copy_from_slice(&self.transmit.0.to_be_bytes());
        b
    }

    /// A client's request (7.3, 8): version 4, mode 3, only the transmit timestamp set. Phai puts
    /// a random value there, not the clock (as RFC 9109 4.1 later advised) and remembers it: the
    /// answer must carry it back as its origin.
    pub fn request(transmit: Stamp, poll: i8) -> Packet {
        Packet { leap: 3, version: 4, mode: MODE_CLIENT, poll, transmit, ..Packet::default() }
    }

    /// The kiss code of a stratum-0 answer (7.4): `RATE`, `DENY`, `RSTR`...
    pub fn kiss(&self) -> Option<String> {
        (self.stratum == 0).then(|| String::from_utf8_lossy(&self.refid).trim_end_matches('\0').to_string())
    }
}

/// One exchange measured (RFC 5905 8): T1 origin (our send), T2 the server's receive, T3 its
/// transmit, T4 our receive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// θ: how far our clock is behind the server's, in seconds (add it to correct).
    pub offset: f64,
    /// δ: the round trip spent on the network.
    pub delay: f64,
    /// ε: the dispersion of this sample: precisions plus the growth over the round trip.
    pub disp: f64,
    /// The server's own distance from its reference: root delay and root dispersion.
    pub root_delay: f64,
    pub root_disp: f64,
    pub stratum: u8,
    pub leap: u8,
    /// The server's reference ID as Phai sends it on when this server is chosen.
    pub refid: [u8; 4],
    /// When the sample was taken (T4).
    pub at: Stamp,
}

/// Why an answer was not used.
#[derive(Debug, Clone, PartialEq)]
pub enum Reject {
    /// Not a server's answer (mode 4).
    Mode(u8),
    /// Its origin is not what we sent: a replay, a duplicate, or someone guessing (8, "bogus").
    Bogus,
    /// A kiss-o'-death (7.4): the code. `RATE` asks to ask less often, `DENY`/`RSTR` to stop.
    Kiss(String),
    /// The server says it is not synchronized itself (leap 3, or stratum 16 and above).
    Unsynchronized,
    /// Its root distance is beyond MAXDISP: too far from any real clock to trust.
    TooFar,
    /// A transmit timestamp of zero.
    Zero,
}

/// The four timestamps worked into a [`Sample`] (8, equations for θ and δ), after the checks.
/// `sent` is what we put in our request's transmit field; `t1` and `t4` our clock's send and
/// receive times; `precision` our clock's (log2 s).
pub fn sample(reply: &Packet, sent: Stamp, t1: Stamp, t4: Stamp, precision: i8) -> Result<Sample, Reject> {
    if reply.mode != MODE_SERVER {
        return Err(Reject::Mode(reply.mode));
    }
    if reply.origin != sent {
        return Err(Reject::Bogus);
    }
    if let Some(code) = reply.kiss() {
        return Err(Reject::Kiss(code));
    }
    if reply.leap == 3 || reply.stratum >= MAXSTRAT {
        return Err(Reject::Unsynchronized);
    }
    if reply.transmit.is_zero() {
        return Err(Reject::Zero);
    }
    let (t2, t3) = (reply.receive, reply.transmit);
    let offset = (t2.minus(t1) + t3.minus(t4)) / 2.0;
    // δ is never below our precision (8: "δ = max(..., ρ)").
    let rho = 2f64.powi(precision as i32);
    let delay = (t4.minus(t1) - t3.minus(t2)).max(rho);
    let disp = 2f64.powi(reply.precision as i32) + rho + PHI * t4.minus(t1);
    let root_delay = short_to_secs(reply.root_delay);
    let root_disp = short_to_secs(reply.root_disp);
    if root_delay / 2.0 + root_disp > MAXDISP {
        return Err(Reject::TooFar);
    }
    Ok(Sample {
        offset,
        delay,
        disp,
        root_delay,
        root_disp,
        stratum: reply.stratum,
        leap: reply.leap,
        refid: reply.refid,
        at: t4,
    })
}

/// The clock filter of RFC 5905 10: the last eight samples of one server. The one with the least
/// delay is the best (the network added least to it); jitter is how much the others differ from it.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    samples: Vec<Sample>,
}

impl Filter {
    pub const SIZE: usize = 8;

    pub fn add(&mut self, s: Sample) {
        if self.samples.len() == Self::SIZE {
            self.samples.remove(0);
        }
        self.samples.push(s);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The best sample, with its dispersion grown by the time since it was taken (10).
    pub fn best(&self, now: Stamp) -> Option<Sample> {
        let mut best = *self.samples.iter().min_by(|a, b| a.delay.total_cmp(&b.delay))?;
        best.disp += PHI * now.minus(best.at).max(0.0);
        Some(best)
    }

    /// The RMS of the other samples' offsets from the best one (10, ψ).
    pub fn jitter(&self) -> f64 {
        let Some(best) = self.samples.iter().min_by(|a, b| a.delay.total_cmp(&b.delay)) else { return 0.0 };
        if self.samples.len() < 2 {
            return 0.0;
        }
        let sum: f64 = self.samples.iter().map(|s| (s.offset - best.offset).powi(2)).sum();
        (sum / (self.samples.len() - 1) as f64).sqrt()
    }
}

/// One server's view at selection time.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub name: String,
    pub sample: Sample,
    pub jitter: f64,
}

impl Candidate {
    /// Root distance λ (11.2, "root synchronization distance"): how far, at most, this server's
    /// answer can be from true time.
    pub fn distance(&self) -> f64 {
        let s = &self.sample;
        (s.root_delay + s.delay).max(1e-3) / 2.0 + s.root_disp + s.disp + self.jitter
    }
}

/// The outcome of [`select`].
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The servers kept (truechimers), by index into the candidates.
    pub kept: Vec<usize>,
    /// The one whose stratum, refid and root distance Phai sends on (11.2.3: least distance).
    pub peer: usize,
    /// The combined offset (11.2.3: weighted by 1/λ).
    pub offset: f64,
}

/// The selection algorithm of RFC 5905 11.2.1 (Marzullo's intersection): each server says true
/// time lies in [θ - λ, θ + λ]; find the smallest number f of falsetickers such that at least
/// m - f intervals share a point, and keep those whose offset lies in that shared interval.
/// Then the combine algorithm (11.2.3). None when no majority agrees.
pub fn select(c: &[Candidate]) -> Option<Choice> {
    let m = c.len();
    if m == 0 {
        return None;
    }
    // Endpoints: (value, type) with type -1 lower, 0 midpoint, +1 upper, as 11.2.1's chime list.
    let mut list: Vec<(f64, i32)> = Vec::new();
    for x in c {
        let (o, d) = (x.sample.offset, x.distance());
        list.push((o - d, -1));
        list.push((o, 0));
        list.push((o + d, 1));
    }
    list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut allow = 0;
    let (mut low, mut high);
    loop {
        if allow * 2 >= m {
            return None;
        }
        let mut found = 0;
        let mut chime = 0i32;
        low = f64::INFINITY;
        for &(v, t) in &list {
            chime -= t;
            if chime >= (m - allow) as i32 {
                low = v;
                break;
            }
            if t == 0 {
                found += 1;
            }
        }
        chime = 0;
        high = f64::NEG_INFINITY;
        for &(v, t) in list.iter().rev() {
            chime += t;
            if chime >= (m - allow) as i32 {
                high = v;
                break;
            }
            if t == 0 {
                found += 1;
            }
        }
        if found <= allow && low <= high {
            break;
        }
        allow += 1;
    }
    let kept: Vec<usize> =
        (0..m).filter(|&i| c[i].sample.offset >= low && c[i].sample.offset <= high).collect();
    if kept.is_empty() {
        return None;
    }
    let peer = *kept
        .iter()
        .min_by(|&&a, &&b| {
            let key = |i: usize| c[i].sample.stratum as f64 * MAXDISP + c[i].distance();
            key(a).total_cmp(&key(b))
        })
        .unwrap();
    let (mut sum, mut weight) = (0.0, 0.0);
    for &i in &kept {
        let w = 1.0 / c[i].distance();
        sum += c[i].sample.offset * w;
        weight += w;
    }
    Some(Choice { kept, peer, offset: sum / weight })
}

/// What this machine tells the office about its own clock (the system variables of 11.2.3).
#[derive(Debug, Clone, PartialEq)]
pub struct System {
    pub leap: u8,
    pub stratum: u8,
    pub precision: i8,
    pub root_delay: f64,
    pub root_disp: f64,
    pub refid: [u8; 4],
    pub reference: Stamp,
}

impl System {
    /// A machine with no server that answers: it serves its own clock (from its battery-backed
    /// RTC) at stratum 10, refid `LOCL`, as an office with no internet still needs one time for all
    /// its machines. (RFC 5905 leaves "orphan mode" to the implementation; chrony calls this
    /// "local stratum 10".)
    pub fn local(now: Stamp) -> System {
        System {
            leap: 0,
            stratum: 10,
            precision: -20,
            root_delay: 0.0,
            root_disp: 0.01,
            refid: *b"LOCL",
            reference: now,
        }
    }

    /// Synchronized to `peer` through `addr` (an IPv4 address, the refid of 7.3 for stratum > 1).
    pub fn from_peer(peer: &Candidate, addr: [u8; 4], now: Stamp) -> System {
        let s = &peer.sample;
        System {
            leap: s.leap,
            stratum: (s.stratum + 1).min(MAXSTRAT - 1),
            precision: -20,
            root_delay: s.root_delay + s.delay,
            root_disp: s.root_disp + s.disp + peer.jitter + s.offset.abs(),
            refid: addr,
            reference: now,
        }
    }
}

/// The answer to a client's request (RFC 5905 9.2, 8: fast_xmit): mode 4, our origin is their
/// transmit, the receive and transmit times ours. None for anything but a client's mode 3 (no
/// control or private modes: they are what made NTP an amplifier, RFC 8633 3.3).
pub fn answer(req: &Packet, sys: &System, received: Stamp, now: Stamp) -> Option<Packet> {
    if req.mode != MODE_CLIENT {
        return None;
    }
    Some(Packet {
        leap: sys.leap,
        version: req.version,
        mode: MODE_SERVER,
        stratum: sys.stratum,
        poll: req.poll.clamp(4, 17),
        precision: sys.precision,
        root_delay: secs_to_short(sys.root_delay),
        root_disp: secs_to_short(sys.root_disp + PHI * now.minus(sys.reference).max(0.0)),
        refid: sys.refid,
        reference: sys.reference,
        origin: req.transmit,
        receive: received,
        transmit: now,
    })
}

/// A random 64-bit value for a request's transmit field (RFC 9109 4.1), from the kernel.
pub fn random_stamp() -> Stamp {
    use std::io::Read;
    let mut b = [0u8; 8];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok() {
        return Stamp(u64::from_be_bytes(b));
    }
    // Not Linux (a test on Windows): the clock's bits mixed, still unpredictable enough here.
    let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    Stamp(n.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (std::process::id() as u64) << 17)
}

/// The reference id a server synchronized to `peer` gives (RFC 5905 7.3): an IPv4 peer's address;
/// for an IPv6 peer the first four octets of the MD5 hash of its address.
pub fn refid_for(peer: IpAddr) -> [u8; 4] {
    match peer {
        IpAddr::V4(v) => v.octets(),
        IpAddr::V6(v) => {
            let h = phai_crypto::md::md5(&v.octets());
            [h[0], h[1], h[2], h[3]]
        }
    }
}

/// The addresses of a server's name to ask: IPv4 first, then IPv6, `n` at most, each once. IPv4
/// comes first because an office with IPv6 on its LAN often has none to the internet, and a name
/// that gives only IPv6 is still asked.
pub fn pick_addresses(addrs: impl Iterator<Item = SocketAddr>, n: usize) -> Vec<SocketAddr> {
    let all: Vec<SocketAddr> = addrs.take(64).collect();
    let mut out: Vec<SocketAddr> = Vec::new();
    for a in all.iter().filter(|a| a.is_ipv4()).chain(all.iter().filter(|a| a.is_ipv6())) {
        if !out.contains(a) && out.len() < n {
            out.push(*a);
        }
    }
    out
}

/// How a server's address is written for people (`phai-ntp status`, `query`): an IPv6 link-local
/// address with the interface it is reached through (`fe80::1%eth1`, RFC 4007 11), because without
/// it the address does not say where it is; the interface's number when its name is not known or
/// is no interface name (it must stay one word: the status file is read by spaces); any other
/// address as it is.
pub fn address_text(a: SocketAddr, zone: &str) -> String {
    match a {
        SocketAddr::V6(v6) if (v6.ip().segments()[0] & 0xffc0) == 0xfe80 => {
            let named = !zone.is_empty() && zone.len() <= 15 && zone.bytes().all(|b| b.is_ascii_graphic() && b != b'/' && b != b'%');
            if named {
                format!("{}%{zone}", v6.ip())
            } else if v6.scope_id() != 0 {
                format!("{}%{}", v6.ip(), v6.scope_id())
            } else {
                v6.ip().to_string()
            }
        }
        _ => a.ip().to_string(),
    }
}

/// The most clients [`Limiter`] remembers: IPv6 lets one asker use any number of addresses, so the
/// list is bounded, not only aged.
pub const LIMIT_CLIENTS: usize = 4096;

/// Rate limiting for the server side (RFC 8633 3.4): a client asking again within 900 ms is not
/// answered. At most [`LIMIT_CLIENTS`] are remembered; past that the ones older than 10 s are
/// dropped, and when a flood of new addresses keeps it full, all of them (for a moment every client
/// is answered once more, which is less harm than memory without end).
#[derive(Debug, Default)]
pub struct Limiter {
    last: std::collections::HashMap<IpAddr, std::time::Instant>,
}

impl Limiter {
    /// Whether to answer `from` at `now`.
    pub fn allow(&mut self, from: IpAddr, now: std::time::Instant) -> bool {
        if self.last.get(&from).is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_millis(900)) {
            return false;
        }
        if self.last.len() >= LIMIT_CLIENTS {
            self.last.retain(|_, t| now.saturating_duration_since(*t) < Duration::from_secs(10));
            if self.last.len() >= LIMIT_CLIENTS {
                self.last.clear();
            }
        }
        self.last.insert(from, now);
        true
    }

    pub fn len(&self) -> usize {
        self.last.len()
    }

    pub fn is_empty(&self) -> bool {
        self.last.is_empty()
    }
}

#[cfg(test)]
mod tests;
