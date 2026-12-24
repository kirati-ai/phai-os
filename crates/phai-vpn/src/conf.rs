//! `/etc/phai/vpn.conf` reader and writer, RFC 4648 Base64 32-byte key codec, subnet collision
//! avoidance, and standard WireGuard client configuration generator (`docs/vpn.md`).

use std::collections::HashSet;
use std::fmt;

use crate::{DEFAULT_MTU, DEFAULT_PORT};

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes a 32-byte key as standard 44-character Base64 ending with `=` (RFC 4648 section 4).
pub fn encode_key(key: &[u8; 32]) -> String {
    let mut out = String::with_capacity(44);
    for chunk in key.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn b64_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes a canonical 44-character Base64 string into a 32-byte key, rejecting non-zero padding bits.
pub fn decode_key(s: &str) -> Option<[u8; 32]> {
    let bytes = s.trim().as_bytes();
    if bytes.len() != 44 || bytes[43] != b'=' || bytes[42] == b'=' {
        return None;
    }
    let mut out = [0u8; 32];
    let mut pos = 0usize;
    for i in 0..10 {
        let a = b64_val(bytes[i * 4])?;
        let b = b64_val(bytes[i * 4 + 1])?;
        let c = b64_val(bytes[i * 4 + 2])?;
        let d = b64_val(bytes[i * 4 + 3])?;
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out[pos] = (n >> 16) as u8;
        out[pos + 1] = (n >> 8) as u8;
        out[pos + 2] = n as u8;
        pos += 3;
    }
    let a = b64_val(bytes[40])?;
    let b = b64_val(bytes[41])?;
    let c = b64_val(bytes[42])?;
    if (c & 0x03) != 0 {
        return None;
    }
    let n = (a << 18) | (b << 12) | (c << 6);
    out[30] = (n >> 16) as u8;
    out[31] = (n >> 8) as u8;
    Some(out)
}

/// Parses an IPv4 dotted quad (`10.99.0.1`) strictly (no leading zeroes or extra parts).
pub fn parse_ipv4(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = s.trim().split('.');
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        *slot = p.parse::<u8>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

pub fn format_ipv4(ip: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
}

/// An IPv4 address or prefix (`10.99.0.1/24` holds the host address `10.99.0.1` and prefix length `24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Net {
    pub addr: [u8; 4],
    pub prefix: u8,
}

impl Ipv4Net {
    pub fn parse(s: &str) -> Option<Ipv4Net> {
        let (ip_s, p_s) = s.trim().split_once('/')?;
        let addr = parse_ipv4(ip_s)?;
        let prefix = p_s.parse::<u8>().ok()?;
        if prefix > 32 {
            return None;
        }
        Some(Ipv4Net { addr, prefix })
    }

    pub fn mask(self) -> u32 {
        if self.prefix == 0 {
            0
        } else {
            u32::MAX << (32 - self.prefix)
        }
    }

    pub fn network_u32(self) -> u32 {
        u32::from_be_bytes(self.addr) & self.mask()
    }

    pub fn broadcast_u32(self) -> u32 {
        self.network_u32() | !self.mask()
    }

    pub fn network_addr(self) -> [u8; 4] {
        self.network_u32().to_be_bytes()
    }

    pub fn contains(self, ip: [u8; 4]) -> bool {
        (u32::from_be_bytes(ip) & self.mask()) == self.network_u32()
    }

    /// True if `ip` is a usable host address inside this subnet (not network or broadcast on `/0..=30`).
    pub fn is_usable_host(self, ip: [u8; 4]) -> bool {
        if !self.contains(ip) {
            return false;
        }
        if self.prefix <= 30 {
            let v = u32::from_be_bytes(ip);
            v != self.network_u32() && v != self.broadcast_u32()
        } else {
            true
        }
    }

    pub fn overlaps(self, other: Ipv4Net) -> bool {
        let m = self.mask() & other.mask();
        (u32::from_be_bytes(self.addr) & m) == (u32::from_be_bytes(other.addr) & m)
    }

    pub fn format_network(self) -> String {
        format!("{}/{}", format_ipv4(self.network_addr()), self.prefix)
    }
}

impl fmt::Display for Ipv4Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", format_ipv4(self.addr), self.prefix)
    }
}

/// Second-layer authentication mode (`docs/vpn.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    Password,
    PasswordTotp,
    KeyOnly,
}

impl AuthMode {
    pub fn parse(s: &str) -> Option<AuthMode> {
        match s.trim() {
            "password" => Some(AuthMode::Password),
            "password+totp" => Some(AuthMode::PasswordTotp),
            "key-only" => Some(AuthMode::KeyOnly),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AuthMode::Password => "password",
            AuthMode::PasswordTotp => "password+totp",
            AuthMode::KeyOnly => "key-only",
        }
    }
}

/// Network scope reachable by connected VPN clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    OfficeLan,
    ServerOnly,
}

impl Reach {
    pub fn parse(s: &str) -> Option<Reach> {
        match s.trim() {
            "office-lan" => Some(Reach::OfficeLan),
            "server-only" => Some(Reach::ServerOnly),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Reach::OfficeLan => "office-lan",
            Reach::ServerOnly => "server-only",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceConfig {
    pub name: String,
    pub user: String,
    pub public_key: [u8; 32],
    pub psk: [u8; 32],
    pub ip: [u8; 4],
    pub lan: Option<Ipv4Net>,
    pub auth: Option<AuthMode>,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnConfig {
    pub port: u16,
    pub endpoint: String,
    pub subnet: Ipv4Net,
    pub reach: Reach,
    pub allow_groups: Vec<String>,
    pub auth: AuthMode,
    pub session_hours: u32,
    pub idle_minutes: u32,
    pub devices: Vec<DeviceConfig>,
}

impl Default for VpnConfig {
    fn default() -> Self {
        VpnConfig {
            port: DEFAULT_PORT,
            endpoint: String::new(),
            subnet: Ipv4Net { addr: [10, 99, 0, 1], prefix: 24 },
            reach: Reach::OfficeLan,
            allow_groups: vec!["vpn".into(), "admins".into()],
            auth: AuthMode::Password,
            session_hours: 12,
            idle_minutes: 60,
            devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl ConfigError {
    pub fn thai(&self) -> String {
        format!("ค่าตั้ง VPN บรรทัดที่ {}: {}", self.line, self.reason)
    }
}

fn valid_ident(s: &str, max_len: usize, allow_digit_start: bool) -> bool {
    if s.is_empty() || s.len() > max_len {
        return false;
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap();
    let ok_first = first.is_ascii_lowercase()
        || first == '_'
        || (allow_digit_start && first.is_ascii_digit());
    if !ok_first {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl VpnConfig {
    /// Picks a `/24` VPN subnet (`10.99.0.1/24`, `10.99.1.1/24`, ..., `172.30.99.1/24`) that does
    /// not overlap any existing route on the Server (`docs/vpn.md`).
    pub fn pick_non_overlapping_subnet(existing_routes: &[Ipv4Net]) -> Ipv4Net {
        for third in 0u8..=254 {
            let cand = Ipv4Net { addr: [10, 99, third, 1], prefix: 24 };
            if !existing_routes.iter().any(|r| r.overlaps(cand)) {
                return cand;
            }
        }
        for third in 0u8..=254 {
            let cand = Ipv4Net { addr: [172, 30, third, 1], prefix: 24 };
            if !existing_routes.iter().any(|r| r.overlaps(cand)) {
                return cand;
            }
        }
        Ipv4Net { addr: [10, 99, 0, 1], prefix: 24 }
    }

    /// Effective authentication mode of `device` (device override or server default).
    pub fn effective_auth(&self, device: &DeviceConfig) -> AuthMode {
        device.auth.unwrap_or(self.auth)
    }

    /// Removes every device belonging to `user` when that person is deleted from Phai Directory.
    pub fn remove_user_devices(&mut self, user: &str) -> usize {
        let before = self.devices.len();
        self.devices.retain(|d| d.user != user);
        before - self.devices.len()
    }

    /// Finds the next unused client IP inside `self.subnet` (starting at offset `.10` when `/24`).
    pub fn next_free_ip(&self) -> Option<[u8; 4]> {
        if self.subnet.prefix > 30 {
            return None;
        }
        let used: HashSet<[u8; 4]> = self
            .devices
            .iter()
            .map(|d| d.ip)
            .chain(std::iter::once(self.subnet.addr))
            .collect();
        let net = self.subnet.network_u32();
        let bcast = self.subnet.broadcast_u32();
        let start_offset = if bcast - net > 16 { 10 } else { 1 };
        for host in (net + start_offset)..bcast {
            let ip = host.to_be_bytes();
            if !used.contains(&ip) {
                return Some(ip);
            }
        }
        for host in (net + 1)..(net + start_offset).min(bcast) {
            let ip = host.to_be_bytes();
            if !used.contains(&ip) {
                return Some(ip);
            }
        }
        None
    }

    /// Parses `/etc/phai/vpn.conf`, checking every constraint and reporting 1-based line numbers.
    pub fn parse(text: &str) -> Result<VpnConfig, ConfigError> {
        let mut cfg = VpnConfig::default();
        struct PartialDev {
            line: usize,
            name: String,
            user: Option<String>,
            public_key: Option<[u8; 32]>,
            psk: [u8; 32],
            ip: Option<[u8; 4]>,
            lan: Option<Ipv4Net>,
            auth: Option<AuthMode>,
            created: String,
        }
        let mut cur: Option<PartialDev> = None;
        let mut raw_devs: Vec<PartialDev> = Vec::new();

        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let stripped = raw_line.split('#').next().unwrap_or("").trim();
            if stripped.is_empty() {
                continue;
            }
            if let Some(inner) = stripped.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                if let Some(prev) = cur.take() {
                    raw_devs.push(prev);
                }
                let inner = inner.trim();
                let Some(name) = inner.strip_prefix("device ").map(str::trim) else {
                    return Err(ConfigError { line: line_no, reason: "expected [device <name>]".into() });
                };
                if !valid_ident(name, 48, true) {
                    return Err(ConfigError {
                        line: line_no,
                        reason: format!("invalid device name {name:?}"),
                    });
                }
                cur = Some(PartialDev {
                    line: line_no,
                    name: name.to_string(),
                    user: None,
                    public_key: None,
                    psk: [0u8; 32],
                    ip: None,
                    lan: None,
                    auth: None,
                    created: String::new(),
                });
                continue;
            }

            let Some((k, v)) = stripped.split_once('=') else {
                return Err(ConfigError { line: line_no, reason: "expected key = value".into() });
            };
            let (k, v) = (k.trim(), v.trim());

            if let Some(dev) = cur.as_mut() {
                match k {
                    "user" => {
                        let Some(login) = phai_sys::login::typed(v) else {
                            return Err(ConfigError {
                                line: line_no,
                                reason: format!("invalid directory user {v:?}"),
                            });
                        };
                        dev.user = Some(login);
                    }
                    "public-key" => {
                        let pk = decode_key(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: "invalid base64 public-key".into(),
                        })?;
                        if crate::ct_is_zero(&pk) {
                            return Err(ConfigError {
                                line: line_no,
                                reason: "all-zero public-key is not allowed".into(),
                            });
                        }
                        dev.public_key = Some(pk);
                    }
                    "psk" => {
                        dev.psk = decode_key(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: "invalid base64 psk".into(),
                        })?;
                    }
                    "ip" => {
                        let ip = parse_ipv4(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("invalid IPv4 address {v:?}"),
                        })?;
                        dev.ip = Some(ip);
                    }
                    "lan" => {
                        let net = Ipv4Net::parse(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("invalid CIDR {v:?}"),
                        })?;
                        dev.lan = Some(net);
                    }
                    "auth" => {
                        let a = AuthMode::parse(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("unknown auth mode {v:?}"),
                        })?;
                        dev.auth = Some(a);
                    }
                    "created" => dev.created = v.to_string(),
                    _ => {
                        return Err(ConfigError {
                            line: line_no,
                            reason: format!("unknown device setting {k:?}"),
                        });
                    }
                }
            } else {
                match k {
                    "port" => {
                        let p = v.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(|| {
                            ConfigError { line: line_no, reason: "port must be 1..=65535".into() }
                        })?;
                        cfg.port = p;
                    }
                    "endpoint" => cfg.endpoint = v.to_string(),
                    "subnet" => {
                        let sub = Ipv4Net::parse(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("invalid subnet {v:?}"),
                        })?;
                        if sub.prefix > 30 || !sub.is_usable_host(sub.addr) {
                            return Err(ConfigError {
                                line: line_no,
                                reason: "subnet must be /0..=/30 with a valid server host IP".into(),
                            });
                        }
                        cfg.subnet = sub;
                    }
                    "reach" => {
                        cfg.reach = Reach::parse(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("unknown reach {v:?}"),
                        })?;
                    }
                    "allow-groups" => {
                        let groups: Vec<String> =
                            v.split_whitespace().map(str::to_string).collect();
                        if groups.is_empty()
                            || !groups.iter().all(|g| valid_ident(g, 32, false))
                        {
                            return Err(ConfigError {
                                line: line_no,
                                reason: "allow-groups requires one or more valid group names".into(),
                            });
                        }
                        cfg.allow_groups = groups;
                    }
                    "auth" => {
                        cfg.auth = AuthMode::parse(v).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("unknown auth mode {v:?}"),
                        })?;
                    }
                    "session-hours" => {
                        let h = v.parse::<u32>().ok().filter(|&h| (1..=168).contains(&h)).ok_or_else(|| {
                            ConfigError { line: line_no, reason: "session-hours must be 1..=168".into() }
                        })?;
                        cfg.session_hours = h;
                    }
                    "idle-minutes" => {
                        let m = v.parse::<u32>().ok().filter(|&m| (1..=1440).contains(&m)).ok_or_else(|| {
                            ConfigError { line: line_no, reason: "idle-minutes must be 1..=1440".into() }
                        })?;
                        cfg.idle_minutes = m;
                    }
                    _ => {
                        return Err(ConfigError {
                            line: line_no,
                            reason: format!("unknown setting {k:?}"),
                        });
                    }
                }
            }
        }
        if let Some(prev) = cur.take() {
            raw_devs.push(prev);
        }

        let mut names = HashSet::new();
        let mut keys = HashSet::new();
        let mut ips = HashSet::new();
        ips.insert(cfg.subnet.addr);
        let mut lans: Vec<Ipv4Net> = Vec::new();

        for d in raw_devs {
            if !names.insert(d.name.clone()) {
                return Err(ConfigError {
                    line: d.line,
                    reason: format!("duplicate device name {:?}", d.name),
                });
            }
            let user = d.user.ok_or_else(|| ConfigError {
                line: d.line,
                reason: format!("device {:?} is missing user", d.name),
            })?;
            let public_key = d.public_key.ok_or_else(|| ConfigError {
                line: d.line,
                reason: format!("device {:?} is missing public-key", d.name),
            })?;
            if !keys.insert(public_key) {
                return Err(ConfigError {
                    line: d.line,
                    reason: format!("device {:?} reuses another device's public-key", d.name),
                });
            }
            let ip = d.ip.ok_or_else(|| ConfigError {
                line: d.line,
                reason: format!("device {:?} is missing ip", d.name),
            })?;
            if !cfg.subnet.is_usable_host(ip) {
                return Err(ConfigError {
                    line: d.line,
                    reason: format!("ip {} is outside subnet {}", format_ipv4(ip), cfg.subnet),
                });
            }
            if !ips.insert(ip) {
                return Err(ConfigError {
                    line: d.line,
                    reason: format!("ip {} is already assigned", format_ipv4(ip)),
                });
            }
            if let Some(lan) = d.lan {
                if lan.overlaps(cfg.subnet) || lans.iter().any(|other| other.overlaps(lan)) {
                    return Err(ConfigError {
                        line: d.line,
                        reason: format!("branch lan {} overlaps VPN subnet or another branch", lan),
                    });
                }
                lans.push(lan);
            }
            cfg.devices.push(DeviceConfig {
                name: d.name,
                user,
                public_key,
                psk: d.psk,
                ip,
                lan: d.lan,
                auth: d.auth,
                created: d.created,
            });
        }
        Ok(cfg)
    }

    /// Formats `/etc/phai/vpn.conf` canonically.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("port = {}\n", self.port));
        if !self.endpoint.is_empty() {
            out.push_str(&format!("endpoint = {}\n", self.endpoint));
        }
        out.push_str(&format!("subnet = {}\n", self.subnet));
        out.push_str(&format!("reach = {}\n", self.reach.as_str()));
        out.push_str(&format!("allow-groups = {}\n", self.allow_groups.join(" ")));
        out.push_str(&format!("auth = {}\n", self.auth.as_str()));
        out.push_str(&format!("session-hours = {}\n", self.session_hours));
        out.push_str(&format!("idle-minutes = {}\n", self.idle_minutes));
        for d in &self.devices {
            out.push('\n');
            out.push_str(&format!("[device {}]\n", d.name));
            out.push_str(&format!("user = {}\n", d.user));
            out.push_str(&format!("public-key = {}\n", encode_key(&d.public_key)));
            if !crate::ct_is_zero(&d.psk) {
                out.push_str(&format!("psk = {}\n", encode_key(&d.psk)));
            }
            out.push_str(&format!("ip = {}\n", format_ipv4(d.ip)));
            if let Some(lan) = d.lan {
                out.push_str(&format!("lan = {}\n", lan.format_network()));
            }
            if let Some(auth) = d.auth {
                out.push_str(&format!("auth = {}\n", auth.as_str()));
            }
            if !d.created.is_empty() {
                out.push_str(&format!("created = {}\n", d.created));
            }
        }
        out
    }

    /// Generates a standard WireGuard client configuration (ready for `phai-qr` or `.conf` export).
    /// The caller passes `client_private_key` from memory and wipes it immediately afterwards.
    pub fn client_wireguard_conf(
        &self,
        device: &DeviceConfig,
        client_private_key: &[u8; 32],
        server_public_key: &[u8; 32],
        office_lans: &[Ipv4Net],
        full_tunnel: bool,
        include_dns: bool,
    ) -> String {
        let mut allowed = Vec::new();
        if full_tunnel {
            allowed.push("0.0.0.0/0".to_string());
        } else {
            allowed.push(self.subnet.format_network());
            if self.reach == Reach::OfficeLan {
                for lan in office_lans {
                    let s = lan.format_network();
                    if !allowed.contains(&s) {
                        allowed.push(s);
                    }
                }
            }
        }
        let mut s = String::new();
        s.push_str("[Interface]\n");
        s.push_str(&format!("PrivateKey = {}\n", encode_key(client_private_key)));
        s.push_str(&format!("Address = {}/32\n", format_ipv4(device.ip)));
        if include_dns {
            s.push_str(&format!("DNS = {}\n", format_ipv4(self.subnet.addr)));
        }
        s.push_str(&format!("MTU = {}\n\n", DEFAULT_MTU));
        s.push_str("[Peer]\n");
        s.push_str(&format!("PublicKey = {}\n", encode_key(server_public_key)));
        if !crate::ct_is_zero(&device.psk) {
            s.push_str(&format!("PresharedKey = {}\n", encode_key(&device.psk)));
        }
        if !self.endpoint.is_empty() {
            s.push_str(&format!("Endpoint = {}\n", self.endpoint));
        }
        s.push_str(&format!("AllowedIPs = {}\n", allowed.join(", ")));
        s.push_str("PersistentKeepalive = 25\n");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_key_round_trip_and_non_canonical_rejection() {
        let key: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(9).wrapping_add(3));
        let enc = encode_key(&key);
        assert_eq!(enc.len(), 44);
        assert!(enc.ends_with('='));
        assert_eq!(decode_key(&enc), Some(key));

        // Flipping low padding bits in character 42 must be rejected
        let mut bytes = enc.into_bytes();
        bytes[42] = B64_TABLE[(b64_val(bytes[42]).unwrap() ^ 1) as usize];
        let non_canon = String::from_utf8(bytes).unwrap();
        assert_eq!(decode_key(&non_canon), None);
    }

    #[test]
    fn parse_round_trip_user_removal_and_errors() {
        let pk1 = encode_key(&[0x11; 32]);
        let psk1 = encode_key(&[0x22; 32]);
        let pk2 = encode_key(&[0x33; 32]);
        let text = format!(
            "port = 51820\n\
             endpoint = vpn.example.co.th:51820\n\
             subnet = 10.99.0.1/24\n\
             reach = office-lan\n\
             allow-groups = vpn admins\n\
             auth = password\n\
             session-hours = 12\n\
             idle-minutes = 60\n\
             \n\
             [device somchai-laptop]\n\
             user = somchai\n\
             public-key = {pk1}\n\
             psk = {psk1}\n\
             ip = 10.99.0.10\n\
             created = 2026-12-13\n\
             \n\
             [device branch-cm]\n\
             user = admin\n\
             public-key = {pk2}\n\
             ip = 10.99.0.2\n\
             lan = 192.168.60.0/24\n\
             auth = key-only\n"
        );
        let mut cfg = VpnConfig::parse(&text).unwrap();
        assert_eq!(cfg.devices.len(), 2);
        assert_eq!(cfg.next_free_ip(), Some([10, 99, 0, 11]));

        // Canonical write -> parse gives identical VpnConfig
        let written = cfg.to_text();
        assert_eq!(VpnConfig::parse(&written).unwrap(), cfg);

        // Standard WireGuard client .conf has split-tunnel AllowedIPs + DNS
        let wg_conf = cfg.client_wireguard_conf(
            &cfg.devices[0],
            &[0x99; 32],
            &[0x88; 32],
            &[Ipv4Net { addr: [192, 168, 50, 1], prefix: 24 }],
            false,
            true,
        );
        assert!(wg_conf.contains("AllowedIPs = 10.99.0.0/24, 192.168.50.0/24"));
        assert!(wg_conf.contains("DNS = 10.99.0.1"));

        // Deleting somchai removes his devices cleanly
        assert_eq!(cfg.remove_user_devices("somchai"), 1);
        assert_eq!(cfg.devices.len(), 1);

        // Duplicate IP or server IP collision reports exact section line
        let bad = format!(
            "subnet = 10.99.0.1/24\n\
             [device d1]\n\
             user = somchai\n\
             public-key = {pk1}\n\
             ip = 10.99.0.1\n"
        );
        let err = VpnConfig::parse(&bad).unwrap_err();
        assert_eq!(err.line, 2);
    }

    #[test]
    fn non_overlapping_subnet_avoids_existing_lan() {
        let existing = [
            Ipv4Net { addr: [10, 99, 0, 5], prefix: 24 },
            Ipv4Net { addr: [10, 99, 1, 1], prefix: 24 },
        ];
        assert_eq!(
            VpnConfig::pick_non_overlapping_subnet(&existing),
            Ipv4Net { addr: [10, 99, 2, 1], prefix: 24 }
        );
    }
}
