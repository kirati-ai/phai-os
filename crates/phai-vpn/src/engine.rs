//! Multi-peer WireGuard server engine with Cryptokey Routing, `UnderLoad` cookie protection,
//! authenticated roaming, and Phai Directory's two-layer authentication gate (`docs/vpn.md`).

use std::collections::{HashMap, HashSet};

use phai_crypto::x25519;

use crate::conf::{AuthMode, DeviceConfig, Ipv4Net, Reach, VpnConfig};
use crate::wire::{
    build_response, open_transport, parse_initiation_static, seal_transport,
    verify_initiation_timestamp, verify_mac1, CookieProtector, SessionKeys, TransportError,
    INITIATION_LEN,
};
use crate::{
    Tai64n, DEFAULT_MTU, GATE_PORT, MIN_HANDSHAKE_INTERVAL_SECS, REJECT_AFTER_TIME_SECS,
};

/// Default handshake rate per second above which `Cookie Reply` (Type 3) is required before X25519.
pub const UNDER_LOAD_HANDSHAKES_PER_SEC: u32 = 50;

/// Peer UDP endpoint bytes (e.g., 4-byte IPv4 + 2-byte port, or 16-byte IPv6 + 2-byte port).
pub type Endpoint = Vec<u8>;

/// Session sign-in state for second-layer authentication inside the tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthState {
    Locked,
    Unlocked { signed_in_at: u64, last_active: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerStatus {
    pub device: String,
    pub user: String,
    pub ip: [u8; 4],
    pub endpoint: Option<Endpoint>,
    pub connected: bool,
    pub auth_state: AuthState,
    pub last_handshake: Option<u64>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UdpOutcome {
    /// Send a UDP response (Type 2 Handshake Response or Type 3 Cookie Reply) back to the sender.
    Reply(Vec<u8>),
    /// Forward a decrypted, Cryptokey-verified, policy-permitted inner IP packet to `phai-vpn0`.
    ForwardToTun { device: String, user: String, packet: Vec<u8> },
    /// Authenticated empty keepalive packet (endpoint and timers updated; nothing sent to `tun`).
    Keepalive { device: String },
    /// Packet dropped silently (never replies to unauthenticated/disallowed traffic).
    Dropped(DropReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    Malformed,
    BadMac1,
    UnknownPeer,
    AccountDisabled,
    TimestampReplay,
    RateLimited,
    HandshakeFailed,
    UnknownSessionIndex,
    Transport(TransportError),
    SpoofedSourceIp,
    LockedNeedsSignIn,
    DestinationOutOfReach,
}

struct PeerSlot {
    cfg: DeviceConfig,
    precomputed_ss: [u8; 32],
    endpoint: Option<Endpoint>,
    last_tai64n: Tai64n,
    last_handshake_at: Option<u64>,
    auth_state: AuthState,
    current: Option<SessionKeys>,
    previous: Option<SessionKeys>,
    next: Option<SessionKeys>,
    rx_bytes: u64,
    tx_bytes: u64,
}

impl PeerSlot {
    fn wipe_sessions(&mut self, index_map: &mut HashMap<u32, usize>) {
        for slot in [&mut self.current, &mut self.previous, &mut self.next] {
            if let Some(mut s) = slot.take() {
                index_map.remove(&s.local_index);
                s.zeroize();
            }
        }
        self.auth_state = AuthState::Locked;
    }
}

pub struct VpnEngine {
    server_priv: [u8; 32],
    server_pub: [u8; 32],
    config: VpnConfig,
    office_lans: Vec<Ipv4Net>,
    /// Active Phai Directory users currently permitted to use VPN (enabled, not expired, in `allow-groups`).
    allowed_users: HashSet<String>,
    cookies: CookieProtector,
    peers: Vec<PeerSlot>,
    by_pubkey: HashMap<[u8; 32], usize>,
    by_name: HashMap<String, usize>,
    by_ip: HashMap<[u8; 4], usize>,
    by_index: HashMap<u32, usize>,
    next_index_seed: u32,
    force_under_load: bool,
    handshake_sec: u64,
    handshakes_in_sec: u32,
    pub mtu: usize,
}

impl Drop for VpnEngine {
    fn drop(&mut self) {
        self.server_priv.fill(0);
        for p in &mut self.peers {
            p.precomputed_ss.fill(0);
        }
    }
}

impl VpnEngine {
    pub fn new(
        server_priv: [u8; 32],
        cookie_secret: [u8; 32],
        config: VpnConfig,
        office_lans: Vec<Ipv4Net>,
        allowed_users: HashSet<String>,
        now_secs: u64,
    ) -> VpnEngine {
        let server_pub = x25519::public(&server_priv);
        let mut engine = VpnEngine {
            server_priv,
            server_pub,
            config: VpnConfig::default(),
            office_lans,
            allowed_users,
            cookies: CookieProtector::new(server_pub, cookie_secret, now_secs),
            peers: Vec::new(),
            by_pubkey: HashMap::new(),
            by_name: HashMap::new(),
            by_ip: HashMap::new(),
            by_index: HashMap::new(),
            next_index_seed: 0x5048_4149,
            force_under_load: false,
            handshake_sec: now_secs,
            handshakes_in_sec: 0,
            mtu: DEFAULT_MTU,
        };
        engine.reload_config(config);
        engine
    }

    pub fn server_public_key(&self) -> [u8; 32] {
        self.server_pub
    }

    pub fn set_force_under_load(&mut self, force: bool) {
        self.force_under_load = force;
    }

    /// Updates the set of active Phai Directory logins permitted in `allow-groups`; anyone no
    /// longer in the set has their tunnel sessions wiped immediately (`docs/vpn.md`).
    pub fn set_allowed_users(&mut self, allowed: HashSet<String>) {
        for p in &mut self.peers {
            if !allowed.contains(&p.cfg.user) {
                p.wipe_sessions(&mut self.by_index);
            }
        }
        self.allowed_users = allowed;
    }

    /// Immediately revokes and disconnects every device of `user` (account disabled, password
    /// changed, or removed from group).
    pub fn revoke_user(&mut self, user: &str) -> usize {
        let mut count = 0;
        for p in &mut self.peers {
            if p.cfg.user == user {
                p.wipe_sessions(&mut self.by_index);
                count += 1;
            }
        }
        self.allowed_users.remove(user);
        count
    }

    /// Disconnects one device by name, wiping its session keys and locking it.
    pub fn disconnect_device(&mut self, device_name: &str) -> bool {
        let Some(&idx) = self.by_name.get(device_name) else {
            return false;
        };
        self.peers[idx].wipe_sessions(&mut self.by_index);
        true
    }

    /// Reloads `/etc/phai/vpn.conf` without dropping unchanged active devices.
    pub fn reload_config(&mut self, new_cfg: VpnConfig) {
        let mut old_by_name: HashMap<String, PeerSlot> = HashMap::new();
        for mut p in self.peers.drain(..) {
            if !new_cfg.devices.iter().any(|d| {
                d.name == p.cfg.name
                    && d.user == p.cfg.user
                    && d.public_key == p.cfg.public_key
                    && d.psk == p.cfg.psk
                    && d.ip == p.cfg.ip
                    && new_cfg.effective_auth(d) == self.config.effective_auth(&p.cfg)
            }) {
                p.wipe_sessions(&mut self.by_index);
                p.precomputed_ss.fill(0);
            } else {
                old_by_name.insert(p.cfg.name.clone(), p);
            }
        }
        self.by_pubkey.clear();
        self.by_name.clear();
        self.by_ip.clear();
        self.by_index.clear();

        for d in &new_cfg.devices {
            let idx = self.peers.len();
            let slot = if let Some(mut kept) = old_by_name.remove(&d.name) {
                kept.cfg = d.clone();
                for s in [&kept.current, &kept.previous, &kept.next].into_iter().flatten() {
                    self.by_index.insert(s.local_index, idx);
                }
                kept
            } else {
                let auth_state = match new_cfg.effective_auth(d) {
                    AuthMode::KeyOnly => AuthState::Unlocked { signed_in_at: 0, last_active: 0 },
                    AuthMode::Password | AuthMode::PasswordTotp => AuthState::Locked,
                };
                PeerSlot {
                    precomputed_ss: x25519::x25519(&self.server_priv, &d.public_key),
                    cfg: d.clone(),
                    endpoint: None,
                    last_tai64n: Tai64n::ZERO,
                    last_handshake_at: None,
                    auth_state,
                    current: None,
                    previous: None,
                    next: None,
                    rx_bytes: 0,
                    tx_bytes: 0,
                }
            };
            self.by_pubkey.insert(d.public_key, idx);
            self.by_name.insert(d.name.clone(), idx);
            self.by_ip.insert(d.ip, idx);
            self.peers.push(slot);
        }
        for mut leftover in old_by_name.into_values() {
            leftover.precomputed_ss.fill(0);
        }
        self.config = new_cfg;
    }

    /// The office's networks as they are now: a card that came up, or got its address, after the service began.
    pub fn set_office_lans(&mut self, lans: Vec<Ipv4Net>) {
        self.office_lans = lans;
    }

    /// Marks `device_name` unlocked after the inside-tunnel login gate verifies `user_login`'s
    /// Phai Directory password (and TOTP if required). Refuses if `user_login` does not own the key!
    pub fn unlock_device(&mut self, device_name: &str, user_login: &str, now_secs: u64) -> bool {
        let Some(&idx) = self.by_name.get(device_name) else {
            return false;
        };
        if !self.allowed_users.contains(user_login) {
            return false;
        }
        let peer = &mut self.peers[idx];
        if peer.cfg.user != user_login {
            return false;
        }
        peer.auth_state = AuthState::Unlocked { signed_in_at: now_secs, last_active: now_secs };
        true
    }

    pub fn lock_device(&mut self, device_name: &str) -> bool {
        let Some(&idx) = self.by_name.get(device_name) else {
            return false;
        };
        let peer = &mut self.peers[idx];
        if self.config.effective_auth(&peer.cfg) != AuthMode::KeyOnly {
            peer.auth_state = AuthState::Locked;
        }
        true
    }

    /// Locks every signed-in device of `user` (its password was changed): the tunnels stay up, and the
    /// gate asks for the new password. Returns how many were open.
    pub fn lock_user(&mut self, user: &str) -> usize {
        let mut count = 0;
        for p in &mut self.peers {
            if p.cfg.user == user && matches!(p.auth_state, AuthState::Unlocked { .. }) {
                if self.config.effective_auth(&p.cfg) != AuthMode::KeyOnly {
                    p.auth_state = AuthState::Locked;
                    count += 1;
                }
            }
        }
        count
    }

    /// Periodic maintenance: expires keys older than 180s, rotates cookie secrets every 120s, and
    /// locks idle or expired password sessions.
    pub fn tick(&mut self, now_secs: u64, cookie_entropy: &[u8; 32]) {
        self.cookies.maybe_rotate(now_secs, cookie_entropy);
        let max_session = (self.config.session_hours as u64) * 3600;
        let max_idle = (self.config.idle_minutes as u64) * 60;
        for p in &mut self.peers {
            for slot in [&mut p.current, &mut p.previous, &mut p.next] {
                let expired = slot
                    .as_ref()
                    .is_some_and(|s| now_secs.saturating_sub(s.created_at) >= REJECT_AFTER_TIME_SECS);
                if expired {
                    if let Some(mut s) = slot.take() {
                        self.by_index.remove(&s.local_index);
                        s.zeroize();
                    }
                }
            }
            if self.config.effective_auth(&p.cfg) != AuthMode::KeyOnly {
                if let AuthState::Unlocked { signed_in_at, last_active } = p.auth_state {
                    if now_secs.saturating_sub(signed_in_at) >= max_session
                        || now_secs.saturating_sub(last_active) >= max_idle
                    {
                        p.auth_state = AuthState::Locked;
                    }
                }
            }
        }
    }

    pub fn statuses(&self, now_secs: u64) -> Vec<PeerStatus> {
        self.peers
            .iter()
            .map(|p| {
                let connected = p
                    .current
                    .as_ref()
                    .is_some_and(|s| !s.is_expired(now_secs));
                PeerStatus {
                    device: p.cfg.name.clone(),
                    user: p.cfg.user.clone(),
                    ip: p.cfg.ip,
                    endpoint: p.endpoint.clone(),
                    connected,
                    auth_state: p.auth_state,
                    last_handshake: p.last_handshake_at,
                    rx_bytes: p.rx_bytes,
                    tx_bytes: p.tx_bytes,
                }
            })
            .collect()
    }

    fn alloc_local_index(&mut self, entropy: &[u8; 32]) -> u32 {
        let mut x = u32::from_le_bytes([entropy[0], entropy[1], entropy[2], entropy[3]])
            ^ self.next_index_seed;
        loop {
            self.next_index_seed = self.next_index_seed.wrapping_add(0x9e37_79b9);
            x = x.wrapping_add(self.next_index_seed).max(1);
            if !self.by_index.contains_key(&x) {
                return x;
            }
        }
    }

    /// Processes an incoming UDP datagram on the VPN port (`51820`).
    /// `ephemeral_random` supplies fresh randomness when responding to a handshake or cookie challenge.
    pub fn handle_udp(
        &mut self,
        packet: &[u8],
        from_endpoint: &[u8],
        now_secs: u64,
        ephemeral_random: &[u8; 32],
    ) -> UdpOutcome {
        let Some(&msg_type) = packet.first() else {
            return UdpOutcome::Dropped(DropReason::Malformed);
        };
        match msg_type {
            1 => self.handle_initiation(packet, from_endpoint, now_secs, ephemeral_random),
            4 => self.handle_transport(packet, from_endpoint, now_secs),
            _ => UdpOutcome::Dropped(DropReason::Malformed),
        }
    }

    fn handle_initiation(
        &mut self,
        packet: &[u8],
        from_endpoint: &[u8],
        now_secs: u64,
        ephemeral_random: &[u8; 32],
    ) -> UdpOutcome {
        if packet.len() != INITIATION_LEN {
            return UdpOutcome::Dropped(DropReason::Malformed);
        }
        let Some((mac1, mac2_off)) = verify_mac1(&self.server_pub, packet) else {
            return UdpOutcome::Dropped(DropReason::BadMac1);
        };

        if self.handshake_sec != now_secs {
            self.handshake_sec = now_secs;
            self.handshakes_in_sec = 0;
        }
        self.handshakes_in_sec = self.handshakes_in_sec.saturating_add(1);
        let under_load =
            self.force_under_load || self.handshakes_in_sec > UNDER_LOAD_HANDSHAKES_PER_SEC;

        if under_load && !self.cookies.verify_mac2(packet, mac2_off, from_endpoint) {
            let sender_idx = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
            let nonce: [u8; 24] = ephemeral_random[..24].try_into().unwrap_or([0; 24]);
            let reply = self.cookies.make_cookie_reply(sender_idx, &mac1, from_endpoint, &nonce);
            return UdpOutcome::Reply(reply.to_vec());
        }

        let Some(partial) = parse_initiation_static(&self.server_priv, &self.server_pub, packet) else {
            return UdpOutcome::Dropped(DropReason::HandshakeFailed);
        };
        let Some(&peer_idx) = self.by_pubkey.get(&partial.initiator_static_pub) else {
            return UdpOutcome::Dropped(DropReason::UnknownPeer);
        };
        if !self.allowed_users.contains(&self.peers[peer_idx].cfg.user) {
            self.peers[peer_idx].wipe_sessions(&mut self.by_index);
            return UdpOutcome::Dropped(DropReason::AccountDisabled);
        }

        let pre_ss = self.peers[peer_idx].precomputed_ss;
        let Some((ts, verified)) =
            verify_initiation_timestamp(partial, &self.server_priv, Some(&pre_ss))
        else {
            return UdpOutcome::Dropped(DropReason::HandshakeFailed);
        };

        if ts <= self.peers[peer_idx].last_tai64n {
            return UdpOutcome::Dropped(DropReason::TimestampReplay);
        }
        if let Some(prev_at) = self.peers[peer_idx].last_handshake_at {
            if now_secs.saturating_sub(prev_at) < MIN_HANDSHAKE_INTERVAL_SECS {
                return UdpOutcome::Dropped(DropReason::RateLimited);
            }
        }

        let local_index = self.alloc_local_index(ephemeral_random);
        let psk = self.peers[peer_idx].cfg.psk;
        let Some((resp, _m1, new_sess)) =
            build_response(verified, ephemeral_random, local_index, &psk, None, now_secs)
        else {
            return UdpOutcome::Dropped(DropReason::HandshakeFailed);
        };

        let peer = &mut self.peers[peer_idx];
        peer.last_tai64n = ts;
        peer.last_handshake_at = Some(now_secs);
        peer.endpoint = Some(from_endpoint.to_vec());
        if let Some(mut old_next) = peer.next.replace(new_sess) {
            self.by_index.remove(&old_next.local_index);
            old_next.zeroize();
        }
        self.by_index.insert(local_index, peer_idx);
        if self.config.effective_auth(&peer.cfg) == AuthMode::KeyOnly {
            peer.auth_state = AuthState::Unlocked { signed_in_at: now_secs, last_active: now_secs };
        }
        UdpOutcome::Reply(resp.to_vec())
    }

    fn handle_transport(
        &mut self,
        packet: &[u8],
        from_endpoint: &[u8],
        now_secs: u64,
    ) -> UdpOutcome {
        if packet.len() < 32 {
            return UdpOutcome::Dropped(DropReason::Malformed);
        }
        let recv_idx = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
        let Some(&peer_idx) = self.by_index.get(&recv_idx) else {
            return UdpOutcome::Dropped(DropReason::UnknownSessionIndex);
        };
        if !self.allowed_users.contains(&self.peers[peer_idx].cfg.user) {
            self.peers[peer_idx].wipe_sessions(&mut self.by_index);
            return UdpOutcome::Dropped(DropReason::AccountDisabled);
        }

        let peer = &mut self.peers[peer_idx];
        let mut promoted_next = false;
        let opened = if peer.current.as_ref().is_some_and(|s| s.local_index == recv_idx) {
            open_transport(peer.current.as_mut().unwrap(), packet, now_secs)
        } else if peer.next.as_ref().is_some_and(|s| s.local_index == recv_idx) {
            let r = open_transport(peer.next.as_mut().unwrap(), packet, now_secs);
            if r.is_ok() {
                promoted_next = true;
            }
            r
        } else if peer.previous.as_ref().is_some_and(|s| s.local_index == recv_idx) {
            open_transport(peer.previous.as_mut().unwrap(), packet, now_secs)
        } else {
            return UdpOutcome::Dropped(DropReason::UnknownSessionIndex);
        };

        let inner_opt = match opened {
            Ok(p) => p,
            Err(e) => return UdpOutcome::Dropped(DropReason::Transport(e)),
        };

        if promoted_next {
            let confirmed_next = peer.next.take();
            let old_cur = peer.current.take();
            if let Some(mut old_prev) = peer.previous.take() {
                self.by_index.remove(&old_prev.local_index);
                old_prev.zeroize();
            }
            peer.previous = old_cur;
            peer.current = confirmed_next;
        }

        // Authenticated roaming: update endpoint ONLY after AEAD + replay checks pass!
        peer.endpoint = Some(from_endpoint.to_vec());
        peer.rx_bytes = peer.rx_bytes.saturating_add(packet.len() as u64);
        let dev_name = peer.cfg.name.clone();
        let dev_user = peer.cfg.user.clone();

        let Some(inner) = inner_opt else {
            return UdpOutcome::Keepalive { device: dev_name };
        };

        // Cryptokey Routing + Two-Layer Login Gate check
        if let Err(reason) = self.check_inbound_policy(peer_idx, &inner, now_secs) {
            return UdpOutcome::Dropped(reason);
        }
        UdpOutcome::ForwardToTun { device: dev_name, user: dev_user, packet: inner }
    }

    fn check_inbound_policy(
        &mut self,
        peer_idx: usize,
        inner: &[u8],
        now_secs: u64,
    ) -> Result<(), DropReason> {
        // IPv4 Cryptokey check (`inner_ip_total_len` already verified header length)
        if (inner[0] >> 4) != 4 || inner.len() < 20 {
            return Err(DropReason::DestinationOutOfReach);
        }
        let ihl = ((inner[0] & 0x0f) as usize) * 4;
        let proto = inner[9];
        let src = [inner[12], inner[13], inner[14], inner[15]];
        let dst = [inner[16], inner[17], inner[18], inner[19]];

        let peer = &self.peers[peer_idx];
        let src_ok = src == peer.cfg.ip || peer.cfg.lan.is_some_and(|lan| lan.contains(src));
        if !src_ok {
            return Err(DropReason::SpoofedSourceIp);
        }

        // Expire idle/long sessions before evaluating gate state
        let auth_mode = self.config.effective_auth(&peer.cfg);
        let max_session = (self.config.session_hours as u64) * 3600;
        let max_idle = (self.config.idle_minutes as u64) * 60;
        let mut unlocked = match peer.auth_state {
            AuthState::Locked => false,
            AuthState::Unlocked { signed_in_at, last_active } => {
                if auth_mode == AuthMode::KeyOnly {
                    true
                } else {
                    now_secs.saturating_sub(signed_in_at) < max_session
                        && now_secs.saturating_sub(last_active) < max_idle
                }
            }
        };
        if !unlocked && auth_mode != AuthMode::KeyOnly {
            self.peers[peer_idx].auth_state = AuthState::Locked;
        }

        let server_ip = self.config.subnet.addr;
        if !unlocked {
            // Locked tunnel: allow ONLY the inside-tunnel HTTPS login gate (TCP GATE_PORT) and DNS (53) on server_ip
            if dst != server_ip || inner.len() < ihl + 4 {
                return Err(DropReason::LockedNeedsSignIn);
            }
            let dst_port = u16::from_be_bytes([inner[ihl + 2], inner[ihl + 3]]);
            let allowed_gate = (proto == 6 && dst_port == GATE_PORT)
                || ((proto == 6 || proto == 17) && dst_port == 53);
            if !allowed_gate {
                return Err(DropReason::LockedNeedsSignIn);
            }
            return Ok(());
        }

        // Unlocked: check `Reach` policy
        let dst_ok = match self.config.reach {
            Reach::ServerOnly => dst == server_ip,
            Reach::OfficeLan => {
                dst == server_ip
                    || self.config.subnet.contains(dst)
                    || self.office_lans.iter().any(|lan| lan.contains(dst))
                    || self.peers.iter().any(|other| other.cfg.lan.is_some_and(|l| l.contains(dst)))
            }
        };
        if !dst_ok {
            return Err(DropReason::DestinationOutOfReach);
        }

        if let AuthState::Unlocked { signed_in_at, .. } = self.peers[peer_idx].auth_state {
            self.peers[peer_idx].auth_state = AuthState::Unlocked {
                signed_in_at,
                last_active: now_secs,
            };
        }
        let _ = &mut unlocked;
        Ok(())
    }

    /// Encrypts an outbound inner IPv4 packet from `phai-vpn0` to the matching peer's UDP endpoint.
    /// When a peer is `Locked`, only replies from the inside-tunnel login gate (`GATE_PORT`) or DNS
    /// (`53`) on `server_ip` are sent into that tunnel.
    pub fn encapsulate_from_tun(
        &mut self,
        inner: &[u8],
        now_secs: u64,
    ) -> Option<(Endpoint, Vec<u8>)> {
        if inner.len() < 20 || (inner[0] >> 4) != 4 {
            return None;
        }
        let ihl = ((inner[0] & 0x0f) as usize) * 4;
        if inner.len() < ihl {
            return None;
        }
        let proto = inner[9];
        let src = [inner[12], inner[13], inner[14], inner[15]];
        let dst = [inner[16], inner[17], inner[18], inner[19]];

        let peer_idx = self.by_ip.get(&dst).copied().or_else(|| {
            self.peers
                .iter()
                .position(|p| p.cfg.lan.is_some_and(|lan| lan.contains(dst)))
        })?;

        if !self.allowed_users.contains(&self.peers[peer_idx].cfg.user) {
            self.peers[peer_idx].wipe_sessions(&mut self.by_index);
            return None;
        }

        let server_ip = self.config.subnet.addr;
        if matches!(self.peers[peer_idx].auth_state, AuthState::Locked) {
            if src != server_ip || inner.len() < ihl + 4 {
                return None;
            }
            let src_port = u16::from_be_bytes([inner[ihl], inner[ihl + 1]]);
            let gate_reply = (proto == 6 && src_port == GATE_PORT)
                || ((proto == 6 || proto == 17) && src_port == 53);
            if !gate_reply {
                return None;
            }
        }

        let peer = &mut self.peers[peer_idx];
        let endpoint = peer.endpoint.clone()?;
        let sess = peer.current.as_mut()?;
        let wire_pkt = seal_transport(sess, inner, self.mtu, now_secs).ok()?;
        peer.tx_bytes = peer.tx_bytes.saturating_add(wire_pkt.len() as u64);
        Some((endpoint, wire_pkt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{
        build_initiation, consume_response, open_cookie_reply, open_transport, seal_transport,
    };

    fn make_ipv4_tcp(src: [u8; 4], dst: [u8; 4], src_port: u16, dst_port: u16) -> Vec<u8> {
        let total = 40u16;
        let mut pkt = vec![0u8; 40];
        pkt[0] = 0x45;
        pkt[2..4].copy_from_slice(&total.to_be_bytes());
        pkt[8] = 64;
        pkt[9] = 6; // TCP
        pkt[12..16].copy_from_slice(&src);
        pkt[16..20].copy_from_slice(&dst);
        pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
        pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
        pkt[32] = 0x50;
        pkt
    }

    #[test]
    fn two_layer_auth_gate_cryptokey_roaming_and_instant_revocation() {
        let server_priv = [0x10; 32];
        let somchai_priv = [0x20; 32];
        let somchai_pub = x25519::public(&somchai_priv);
        let psk = [0x30; 32];

        let mut cfg = VpnConfig::default();
        cfg.devices.push(DeviceConfig {
            name: "somchai-laptop".into(),
            user: "somchai".into(),
            public_key: somchai_pub,
            psk,
            ip: [10, 99, 0, 10],
            lan: None,
            auth: None, // defaults to Password (two-layer)
            created: "2026-12-13".into(),
        });

        let office_lan = vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }];
        let mut allowed = HashSet::new();
        allowed.insert("somchai".to_string());

        let mut engine = VpnEngine::new(
            server_priv,
            [0x77; 32],
            cfg,
            office_lan,
            allowed,
            1_000,
        );
        let server_pub = engine.server_public_key();

        // 1. Force UnderLoad -> first initiation without mac2 gets Cookie Reply, no X25519 DoS
        engine.set_force_under_load(true);
        let ep_wifi = vec![203, 0, 113, 10, 0xd0, 0x01];
        let ts1 = Tai64n::from_unix(1_797_120_000, 0);
        let (init1, state1) =
            build_initiation(&somchai_priv, &server_pub, &[0x41; 32], 101, ts1, None).unwrap();
        let UdpOutcome::Reply(cookie_pkt) =
            engine.handle_udp(&init1, &ep_wifi, 1_000, &[0x51; 32])
        else {
            panic!("expected Cookie Reply under load");
        };
        let cookie = open_cookie_reply(&server_pub, 101, &state1.last_mac1, &cookie_pkt).unwrap();

        // 2. Retry with valid cookie -> receives Type 2 Handshake Response
        let ts2 = Tai64n::next_after(1_797_120_000, 0, ts1);
        let (init2, state2) = build_initiation(
            &somchai_priv,
            &server_pub,
            &[0x42; 32],
            102,
            ts2,
            Some(&cookie),
        )
        .unwrap();
        let UdpOutcome::Reply(resp_pkt) =
            engine.handle_udp(&init2, &ep_wifi, 1_000, &[0x52; 32])
        else {
            panic!("expected Handshake Response");
        };
        let mut client_sess = consume_response(state2, &psk, &resp_pkt, 1_000).unwrap();

        // Replay of the exact same Type 1 handshake is dropped (TAI64N anti-replay)
        engine.set_force_under_load(false);
        assert_eq!(
            engine.handle_udp(&init2, &ep_wifi, 1_010, &[0x53; 32]),
            UdpOutcome::Dropped(DropReason::TimestampReplay)
        );

        // 3. Before sign-in (`Locked`): LAN traffic is blocked, login gate (8443) is allowed!
        let lan_pkt = make_ipv4_tcp([10, 99, 0, 10], [192, 168, 50, 20], 50000, 445);
        let wire_lan = seal_transport(&mut client_sess, &lan_pkt, DEFAULT_MTU, 1_010).unwrap();
        assert_eq!(
            engine.handle_udp(&wire_lan, &ep_wifi, 1_010, &[0; 32]),
            UdpOutcome::Dropped(DropReason::LockedNeedsSignIn)
        );

        let gate_pkt = make_ipv4_tcp([10, 99, 0, 10], [10, 99, 0, 1], 50001, GATE_PORT);
        let wire_gate = seal_transport(&mut client_sess, &gate_pkt, DEFAULT_MTU, 1_010).unwrap();
        assert!(matches!(
            engine.handle_udp(&wire_gate, &ep_wifi, 1_010, &[0; 32]),
            UdpOutcome::ForwardToTun { .. }
        ));

        // 4. Another user cannot unlock Somchai's device key!
        assert!(!engine.unlock_device("somchai-laptop", "otheruser", 1_011));
        assert!(engine.unlock_device("somchai-laptop", "somchai", 1_011));

        // 5. Unlocked + Roaming to 4G endpoint: LAN traffic now passes and updates endpoint!
        let ep_4g = vec![198, 51, 100, 88, 0xe1, 0x10];
        let wire_lan2 = seal_transport(&mut client_sess, &lan_pkt, DEFAULT_MTU, 1_012).unwrap();
        assert!(matches!(
            engine.handle_udp(&wire_lan2, &ep_4g, 1_012, &[0; 32]),
            UdpOutcome::ForwardToTun { .. }
        ));

        // Server sends reply back -> routed automatically to new 4G endpoint!
        let reply_from_lan = make_ipv4_tcp([192, 168, 50, 20], [10, 99, 0, 10], 445, 50000);
        let (routed_ep, wire_reply) = engine.encapsulate_from_tun(&reply_from_lan, 1_012).unwrap();
        assert_eq!(routed_ep, ep_4g);
        assert_eq!(
            open_transport(&mut client_sess, &wire_reply, 1_012).unwrap().as_deref(),
            Some(reply_from_lan.as_slice())
        );

        // 6. Cryptokey Routing blocks inner IP spoofing (Somchai pretending to be 10.99.0.99)
        let spoofed = make_ipv4_tcp([10, 99, 0, 99], [192, 168, 50, 20], 50000, 445);
        let wire_spoof = seal_transport(&mut client_sess, &spoofed, DEFAULT_MTU, 1_013).unwrap();
        assert_eq!(
            engine.handle_udp(&wire_spoof, &ep_4g, 1_013, &[0; 32]),
            UdpOutcome::Dropped(DropReason::SpoofedSourceIp)
        );

        // 6b. The office's cable is pulled, then back: out of reach, then in reach again, with no restart
        engine.set_office_lans(Vec::new());
        let out = seal_transport(&mut client_sess, &lan_pkt, DEFAULT_MTU, 1_020).unwrap();
        assert_eq!(engine.handle_udp(&out, &ep_4g, 1_020, &[0; 32]), UdpOutcome::Dropped(DropReason::DestinationOutOfReach));
        engine.set_office_lans(vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }]);
        let back = seal_transport(&mut client_sess, &lan_pkt, DEFAULT_MTU, 1_021).unwrap();
        assert!(matches!(engine.handle_udp(&back, &ep_4g, 1_021, &[0; 32]), UdpOutcome::ForwardToTun { .. }));

        // 7. Background WireGuard 2-minute rekey (at t = 1_130) keeps the user Unlocked without
        // asking for the password again!
        let ts3 = Tai64n::from_unix(1_797_120_130, 0);
        let (init3, state3) =
            build_initiation(&somchai_priv, &server_pub, &[0x43; 32], 103, ts3, None).unwrap();
        let UdpOutcome::Reply(resp3) =
            engine.handle_udp(&init3, &ep_4g, 1_130, &[0x54; 32])
        else {
            panic!("expected rekey Handshake Response");
        };
        let mut rekeyed_sess = consume_response(state3, &psk, &resp3, 1_130).unwrap();
        let wire_after_rekey =
            seal_transport(&mut rekeyed_sess, &lan_pkt, DEFAULT_MTU, 1_131).unwrap();
        assert!(
            matches!(
                engine.handle_udp(&wire_after_rekey, &ep_4g, 1_131, &[0; 32]),
                UdpOutcome::ForwardToTun { .. }
            ),
            "2-minute WireGuard rekey must preserve Unlocked directory session"
        );

        // 8. After 60 minutes of idle (t = 4_800), session returns to Locked even after a fresh handshake
        engine.tick(4_800, &[0xaa; 32]);
        let ts4 = Tai64n::from_unix(1_797_123_800, 0);
        let (init4, state4) =
            build_initiation(&somchai_priv, &server_pub, &[0x44; 32], 104, ts4, None).unwrap();
        let UdpOutcome::Reply(resp4) =
            engine.handle_udp(&init4, &ep_4g, 4_800, &[0x55; 32])
        else {
            panic!("expected Handshake Response after idle");
        };
        let mut post_idle_sess = consume_response(state4, &psk, &resp4, 4_800).unwrap();
        let wire_lan_locked =
            seal_transport(&mut post_idle_sess, &lan_pkt, DEFAULT_MTU, 4_801).unwrap();
        assert_eq!(
            engine.handle_udp(&wire_lan_locked, &ep_4g, 4_801, &[0; 32]),
            UdpOutcome::Dropped(DropReason::LockedNeedsSignIn)
        );

        // 9. The password changed: the device is locked again, the tunnel stays (no new handshake)
        assert!(engine.unlock_device("somchai-laptop", "somchai", 4_802));
        assert_eq!(engine.lock_user("someone-else"), 0);
        assert_eq!(engine.lock_user("somchai"), 1);
        assert_eq!(engine.lock_user("somchai"), 0, "already locked");
        let wire_lan_relocked = seal_transport(&mut post_idle_sess, &lan_pkt, DEFAULT_MTU, 4_802).unwrap();
        assert_eq!(
            engine.handle_udp(&wire_lan_relocked, &ep_4g, 4_802, &[0; 32]),
            UdpOutcome::Dropped(DropReason::LockedNeedsSignIn)
        );

        // 10. Re-unlock, then test instant Phai Directory account revocation (< 2s, zero packet leak)
        assert!(engine.unlock_device("somchai-laptop", "somchai", 4_802));
        assert_eq!(engine.revoke_user("somchai"), 1);
        let wire_after_revoke =
            seal_transport(&mut post_idle_sess, &gate_pkt, DEFAULT_MTU, 4_803).unwrap();
        assert_eq!(
            engine.handle_udp(&wire_after_revoke, &ep_4g, 4_803, &[0; 32]),
            UdpOutcome::Dropped(DropReason::UnknownSessionIndex)
        );
    }
}
