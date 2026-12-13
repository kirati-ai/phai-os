//! WireGuard client configuration (`[Interface]` / `[Peer]`) parser and initiator state machine
//! (`phai-vpn connect`), speaking the exact same protocol as standard WireGuard clients and
//! [`crate::engine::VpnEngine`].

use std::collections::VecDeque;

use crate::conf::{decode_key, ConfigError, Ipv4Net};
use crate::wire::{
    build_initiation, consume_response, open_cookie_reply, open_transport, seal_transport,
    InitiatorHandshake, SessionKeys, COOKIE_REPLY_LEN, RESPONSE_LEN,
};
use crate::{
    Tai64n, COOKIE_REFRESH_SECS, DEFAULT_MTU, KEEPALIVE_TIMEOUT_SECS, REKEY_AFTER_MESSAGES,
    REKEY_AFTER_TIME_SECS, REKEY_TIMEOUT_SECS,
};

const MAX_PENDING_PACKETS: usize = 16;
/// How long handshakes are tried with no answer before giving up (WireGuard's REKEY_ATTEMPT_TIME).
const REKEY_ATTEMPT_SECS: u64 = 90;

#[derive(Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub private_key: [u8; 32],
    pub address: Ipv4Net,
    pub dns: Option<[u8; 4]>,
    pub mtu: usize,
    pub peer_public_key: [u8; 32],
    pub psk: [u8; 32],
    pub endpoint: String,
    pub allowed_ips: Vec<Ipv4Net>,
    pub persistent_keepalive: u64,
}

/// Shown without its private key and PSK (a log or a panic message never carries them).
impl std::fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientConfig")
            .field("address", &self.address)
            .field("dns", &self.dns)
            .field("mtu", &self.mtu)
            .field("endpoint", &self.endpoint)
            .field("allowed_ips", &self.allowed_ips)
            .field("persistent_keepalive", &self.persistent_keepalive)
            .finish_non_exhaustive()
    }
}

impl Drop for ClientConfig {
    fn drop(&mut self) {
        self.private_key.fill(0);
        self.psk.fill(0);
    }
}

impl ClientConfig {
    /// Parses a standard WireGuard `[Interface]` / `[Peer]` `.conf` file (such as the one written
    /// by [`crate::conf::VpnConfig::client_wireguard_conf`]).
    pub fn parse(text: &str) -> Result<ClientConfig, ConfigError> {
        let mut section = "";
        let mut priv_key: Option<[u8; 32]> = None;
        let mut address: Option<Ipv4Net> = None;
        let mut dns: Option<[u8; 4]> = None;
        let mut mtu = DEFAULT_MTU;
        let mut peer_pub: Option<[u8; 32]> = None;
        let mut psk = [0u8; 32];
        let mut endpoint = String::new();
        let mut allowed_ips = Vec::new();
        let mut keepalive = 0u64;

        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let s = raw.split('#').next().unwrap_or("").trim();
            if s.is_empty() {
                continue;
            }
            if let Some(sec) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                let sec = sec.trim();
                if !sec.eq_ignore_ascii_case("Interface") && !sec.eq_ignore_ascii_case("Peer") {
                    return Err(ConfigError {
                        line: line_no,
                        reason: format!("unknown section [{sec}]"),
                    });
                }
                section = if sec.eq_ignore_ascii_case("Interface") { "interface" } else { "peer" };
                continue;
            }
            let Some((k, v)) = s.split_once('=') else {
                return Err(ConfigError { line: line_no, reason: "expected Key = Value".into() });
            };
            let (k, v) = (k.trim(), v.trim());
            match (section, k) {
                ("interface", k) if k.eq_ignore_ascii_case("PrivateKey") => {
                    priv_key = Some(decode_key(v).ok_or_else(|| ConfigError {
                        line: line_no,
                        reason: "invalid PrivateKey".into(),
                    })?);
                }
                ("interface", k) if k.eq_ignore_ascii_case("Address") => {
                    let first = v.split(',').next().unwrap_or("").trim();
                    let net = if first.contains('/') {
                        Ipv4Net::parse(first)
                    } else {
                        crate::conf::parse_ipv4(first).map(|addr| Ipv4Net { addr, prefix: 32 })
                    };
                    address = Some(net.ok_or_else(|| ConfigError {
                        line: line_no,
                        reason: "invalid IPv4 Address".into(),
                    })?);
                }
                ("interface", k) if k.eq_ignore_ascii_case("DNS") => {
                    let first = v.split(',').next().unwrap_or("").trim();
                    dns = crate::conf::parse_ipv4(first);
                }
                ("interface", k) if k.eq_ignore_ascii_case("MTU") => {
                    mtu = v
                        .parse::<usize>()
                        .ok()
                        .filter(|&m| (576..=9000).contains(&m))
                        .ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: "MTU must be 576..=9000".into(),
                        })?;
                }
                ("peer", k) if k.eq_ignore_ascii_case("PublicKey") => {
                    peer_pub = Some(decode_key(v).ok_or_else(|| ConfigError {
                        line: line_no,
                        reason: "invalid PublicKey".into(),
                    })?);
                }
                ("peer", k) if k.eq_ignore_ascii_case("PresharedKey") => {
                    psk = decode_key(v).ok_or_else(|| ConfigError {
                        line: line_no,
                        reason: "invalid PresharedKey".into(),
                    })?;
                }
                ("peer", k) if k.eq_ignore_ascii_case("Endpoint") => {
                    endpoint = v.to_string();
                }
                ("peer", k) if k.eq_ignore_ascii_case("AllowedIPs") => {
                    for part in v.split(',') {
                        let part = part.trim();
                        if part.contains(':') {
                            continue; // skip IPv6 prefixes in IPv4 tunnel config
                        }
                        let net = Ipv4Net::parse(part).ok_or_else(|| ConfigError {
                            line: line_no,
                            reason: format!("invalid AllowedIPs entry {part:?}"),
                        })?;
                        allowed_ips.push(net);
                    }
                }
                ("peer", k) if k.eq_ignore_ascii_case("PersistentKeepalive") => {
                    keepalive = v.parse::<u64>().unwrap_or(0).min(65535);
                }
                _ => {
                    return Err(ConfigError {
                        line: line_no,
                        reason: format!("unexpected key {k:?} in [{section}]"),
                    });
                }
            }
        }
        Ok(ClientConfig {
            private_key: priv_key.ok_or_else(|| ConfigError {
                line: 1,
                reason: "missing PrivateKey in [Interface]".into(),
            })?,
            address: address.ok_or_else(|| ConfigError {
                line: 1,
                reason: "missing Address in [Interface]".into(),
            })?,
            dns,
            mtu,
            peer_public_key: peer_pub.ok_or_else(|| ConfigError {
                line: 1,
                reason: "missing PublicKey in [Peer]".into(),
            })?,
            psk,
            endpoint,
            allowed_ips,
            persistent_keepalive: keepalive,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    SendUdp(Vec<u8>),
    DeliverToTun(Vec<u8>),
    Keepalive,
    None,
}

/// Initiator WireGuard state machine for `phai-vpn connect`.
pub struct ClientTunnel {
    cfg: ClientConfig,
    current: Option<SessionKeys>,
    previous: Option<SessionKeys>,
    in_flight: Option<(InitiatorHandshake, u64)>,
    cookie: Option<([u8; 16], u64)>,
    last_tai64n: Tai64n,
    next_index: u32,
    last_tx_at: u64,
    last_rx_at: u64,
    /// When data went out with nothing come back since: unanswered for KEEPALIVE + REKEY_TIMEOUT,
    /// the server has lost the session (restarted, its settings changed) and a new handshake is made
    /// (whitepaper 6.2), not two minutes later at the next rekey.
    unanswered_since: Option<u64>,
    /// When the handshakes now being tried began (none answered yet).
    trying_since: Option<u64>,
    /// When data (not a keepalive) last came: the passive keepalive answers it (whitepaper 6.5).
    last_data_rx_at: u64,
    pending: VecDeque<Vec<u8>>,
}

impl ClientTunnel {
    pub fn new(cfg: ClientConfig, now_secs: u64) -> ClientTunnel {
        ClientTunnel {
            cfg,
            current: None,
            previous: None,
            in_flight: None,
            cookie: None,
            last_tai64n: Tai64n::ZERO,
            next_index: 0x434c_4e54,
            last_tx_at: now_secs,
            last_rx_at: now_secs,
            last_data_rx_at: 0,
            trying_since: None,
            unanswered_since: None,
            pending: VecDeque::new(),
        }
    }

    pub fn config(&self) -> &ClientConfig {
        &self.cfg
    }

    pub fn is_established(&self, now_secs: u64) -> bool {
        self.current.as_ref().is_some_and(|s| !s.is_expired(now_secs))
    }

    /// Starts (or retries) a Type 1 Handshake Initiation.
    pub fn initiate(&mut self, now_secs: u64, nanos: u32, ephemeral_random: &[u8; 32]) -> Option<Vec<u8>> {
        // an index no one can foresee: a one-way hash of this handshake's random (never its bytes)
        let mut seed = ephemeral_random.to_vec();
        seed.extend_from_slice(b"phai-vpn sender index");
        let d = phai_crypto::blake2s::Blake2s::digest(&seed);
        self.next_index = u32::from_le_bytes([d[0], d[1], d[2], d[3]]).max(1);
        let ts = Tai64n::next_after(now_secs, nanos, self.last_tai64n);
        self.last_tai64n = ts;
        let active_cookie = self.cookie.as_ref().and_then(|(c, at)| {
            (now_secs.saturating_sub(*at) < COOKIE_REFRESH_SECS).then_some(c)
        });
        let (pkt, state) = build_initiation(
            &self.cfg.private_key,
            &self.cfg.peer_public_key,
            ephemeral_random,
            self.next_index,
            ts,
            active_cookie,
        )?;
        self.in_flight = Some((state, now_secs));
        self.trying_since.get_or_insert(now_secs);
        self.last_tx_at = now_secs;
        Some(pkt.to_vec())
    }

    /// Queues or encrypts an outbound inner IP packet from `tun`. Returns UDP packet(s) to send
    /// (may start a handshake if no session exists or rekey time has arrived).
    pub fn send_from_tun(
        &mut self,
        inner: &[u8],
        now_secs: u64,
        nanos: u32,
        ephemeral_random: &[u8; 32],
    ) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let needs_rekey = match &self.current {
            None => true,
            Some(s) => {
                s.is_expired(now_secs)
                    || now_secs.saturating_sub(s.created_at) >= REKEY_AFTER_TIME_SECS
                    || s.send_counter >= REKEY_AFTER_MESSAGES
            }
        };

        if let Some(sess) = self.current.as_mut().filter(|s| !s.is_expired(now_secs)) {
            if let Ok(wire_pkt) = seal_transport(sess, inner, self.cfg.mtu, now_secs) {
                self.last_tx_at = now_secs;
                self.unanswered_since.get_or_insert(now_secs);
                out.push(wire_pkt);
            }
        } else {
            if self.pending.len() >= MAX_PENDING_PACKETS {
                self.pending.pop_front();
            }
            self.pending.push_back(inner.to_vec());
        }

        let in_flight_fresh = self
            .in_flight
            .as_ref()
            .is_some_and(|(_, started)| now_secs.saturating_sub(*started) < REKEY_TIMEOUT_SECS);
        if needs_rekey && !in_flight_fresh {
            if let Some(init) = self.initiate(now_secs, nanos, ephemeral_random) {
                out.push(init);
            }
        }
        out
    }

    /// Processes an incoming UDP packet from the Server (Type 2 Response, Type 3 Cookie Reply, or
    /// Type 4 Transport Data). Returns `(udp_replies_to_send, tun_packets_to_deliver)`.
    pub fn handle_udp(
        &mut self,
        packet: &[u8],
        now_secs: u64,
        nanos: u32,
        ephemeral_random: &[u8; 32],
    ) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let mut udp_out = Vec::new();
        let mut tun_out = Vec::new();
        let Some(&kind) = packet.first() else {
            return (udp_out, tun_out);
        };
        match kind {
            2 if packet.len() == RESPONSE_LEN => {
                // the handshake waiting stays until a response opens: a late or forged one is dropped
                // and the right one still finds it
                let Some((state, _)) = self.in_flight.as_ref() else {
                    return (udp_out, tun_out);
                };
                if packet[8..12] != state.sender_index.to_le_bytes() {
                    return (udp_out, tun_out);
                }
                let Some(mut new_sess) = consume_response(state.clone(), &self.cfg.psk, packet, now_secs)
                else {
                    return (udp_out, tun_out);
                };
                self.in_flight = None;
                self.trying_since = None;
                self.unanswered_since = None;
                self.last_rx_at = now_secs;
                // Drain queued packets or send an immediate empty keepalive to confirm the key on the Server!
                if self.pending.is_empty() {
                    if let Ok(ka) = seal_transport(&mut new_sess, &[], self.cfg.mtu, now_secs) {
                        self.last_tx_at = now_secs;
                        udp_out.push(ka);
                    }
                } else {
                    while let Some(inner) = self.pending.pop_front() {
                        if let Ok(w) = seal_transport(&mut new_sess, &inner, self.cfg.mtu, now_secs)
                        {
                            self.last_tx_at = now_secs;
                            udp_out.push(w);
                        }
                    }
                }
                if let Some(mut old_prev) = self.previous.take() {
                    old_prev.zeroize();
                }
                self.previous = self.current.replace(new_sess);
            }
            3 if packet.len() == COOKIE_REPLY_LEN => {
                if let Some((state, _)) = &self.in_flight {
                    if let Some(c) = open_cookie_reply(
                        &self.cfg.peer_public_key,
                        state.sender_index,
                        &state.last_mac1,
                        packet,
                    ) {
                        self.cookie = Some((c, now_secs));
                        if let Some(retry) = self.initiate(now_secs, nanos, ephemeral_random) {
                            udp_out.push(retry);
                        }
                    }
                }
            }
            4 => {
                let opened = if let Some(cur) = self.current.as_mut() {
                    open_transport(cur, packet, now_secs)
                        .or_else(|_| {
                            self.previous
                                .as_mut()
                                .ok_or(crate::wire::TransportError::WrongIndex)
                                .and_then(|p| open_transport(p, packet, now_secs))
                        })
                } else {
                    Err(crate::wire::TransportError::WrongIndex)
                };
                if let Ok(opt_inner) = opened {
                    self.last_rx_at = now_secs;
                    self.unanswered_since = None;
                    if let Some(inner) = opt_inner {
                        self.last_data_rx_at = now_secs;
                        // only from where the server may send (AllowedIPs, cryptokey routing):
                        // a packet claiming another source is dropped
                        let from = inner.get(12..16).and_then(|b| <[u8; 4]>::try_from(b).ok());
                        if inner.first().is_some_and(|v| v >> 4 == 4) && from.is_some_and(|ip| self.cfg.allowed_ips.iter().any(|n| n.contains(ip))) {
                            tun_out.push(inner);
                        }
                    }
                }
            }
            _ => {}
        }
        (udp_out, tun_out)
    }

    /// Periodic timer tick: sends persistent keepalives, retries timed-out handshakes, and rekeys.
    pub fn tick(&mut self, now_secs: u64, nanos: u32, ephemeral_random: &[u8; 32]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if let Some((_, started)) = &self.in_flight {
            if now_secs.saturating_sub(*started) >= REKEY_TIMEOUT_SECS {
                // tried for REKEY_ATTEMPT_TIME with no answer: given up, and what waited is dropped;
                // the next packet (or the persistent keepalive) starts again (whitepaper 6.4)
                if self.trying_since.is_some_and(|t| now_secs.saturating_sub(t) >= REKEY_ATTEMPT_SECS) {
                    self.in_flight = None;
                    self.trying_since = None;
                    self.pending.clear();
                    return out;
                }
                if let Some(retry) = self.initiate(now_secs, nanos, ephemeral_random) {
                    out.push(retry);
                }
                return out;
            }
        }
        // data went and nothing came back for KEEPALIVE + REKEY_TIMEOUT: the server lost the session
        if self.in_flight.is_none() && self.unanswered_since.is_some_and(|t| now_secs.saturating_sub(t) >= KEEPALIVE_TIMEOUT_SECS + REKEY_TIMEOUT_SECS) {
            self.unanswered_since = None;
            if let Some(init) = self.initiate(now_secs, nanos, ephemeral_random) {
                out.push(init);
            }
            return out;
        }
        // no session and none being made, but one is wanted: made now
        if self.current.is_none() && self.in_flight.is_none() && (self.cfg.persistent_keepalive > 0 || !self.pending.is_empty()) {
            if let Some(init) = self.initiate(now_secs, nanos, ephemeral_random) {
                out.push(init);
            }
            return out;
        }
        if let Some(sess) = self.current.as_mut() {
            if sess.is_expired(now_secs) {
                sess.zeroize();
                self.current = None;
                return out;
            }
            if now_secs.saturating_sub(sess.created_at) >= REKEY_AFTER_TIME_SECS
                && self.in_flight.is_none()
            {
                if let Some(init) = self.initiate(now_secs, nanos, ephemeral_random) {
                    out.push(init);
                }
                return out;
            }
            // persistent when asked (PersistentKeepalive); otherwise only the passive one: data came,
            // nothing went back for KEEPALIVE_TIMEOUT (whitepaper 6.5)
            let persistent = self.cfg.persistent_keepalive > 0 && now_secs.saturating_sub(self.last_tx_at) >= self.cfg.persistent_keepalive;
            let passive = self.last_data_rx_at > self.last_tx_at && now_secs.saturating_sub(self.last_data_rx_at) >= KEEPALIVE_TIMEOUT_SECS;
            if persistent || passive {
                if let Ok(ka) = seal_transport(sess, &[], self.cfg.mtu, now_secs) {
                    self.last_tx_at = now_secs;
                    out.push(ka);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use phai_crypto::x25519;

    use super::*;
    use crate::conf::{AuthMode, DeviceConfig, VpnConfig};
    use crate::engine::{UdpOutcome, VpnEngine};
    use crate::wire::tests::make_ipv4_udp;

    #[test]
    fn client_tunnel_parses_wg_conf_and_talks_to_server_engine() {
        let srv_priv = [0x15; 32];
        let cli_priv = [0x25; 32];
        let psk = [0x35; 32];
        let mut srv_cfg = VpnConfig {
            endpoint: "203.0.113.1:51820".into(),
            auth: AuthMode::KeyOnly,
            ..VpnConfig::default()
        };
        let dev = DeviceConfig {
            name: "desk-home".into(),
            user: "somchai".into(),
            public_key: x25519::public(&cli_priv),
            psk,
            ip: [10, 99, 0, 10],
            lan: None,
            auth: Some(AuthMode::KeyOnly),
            created: "2026-12-13".into(),
        };
        srv_cfg.devices.push(dev.clone());

        let mut allowed = HashSet::new();
        allowed.insert("somchai".to_string());
        let office_lans = vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }];
        let mut server = VpnEngine::new(
            srv_priv,
            [0x45; 32],
            srv_cfg.clone(),
            office_lans.clone(),
            allowed,
            2_000,
        );
        server.set_force_under_load(true); // exercise Cookie Reply challenge automatically!

        let wg_text = srv_cfg.client_wireguard_conf(
            &dev,
            &cli_priv,
            &server.server_public_key(),
            &office_lans,
            false,
            true,
        );
        let cli_cfg = ClientConfig::parse(&wg_text).unwrap();
        assert_eq!(cli_cfg.address, Ipv4Net { addr: [10, 99, 0, 10], prefix: 32 });
        assert_eq!(cli_cfg.allowed_ips.len(), 2);

        let mut client = ClientTunnel::new(cli_cfg, 2_000);
        let ping = make_ipv4_udp([10, 99, 0, 10], [192, 168, 50, 5], 8080, b"hello-office");

        // 1. Client queues packet and emits Type 1 Initiation
        let pkts1 = client.send_from_tun(&ping, 2_000, 0, &[0x61; 32]);
        assert_eq!(pkts1.len(), 1);

        // 2. Server is UnderLoad -> replies with Type 3 Cookie Reply
        let ep = [198, 51, 100, 7, 0xd0, 0x05];
        let UdpOutcome::Reply(cookie_reply) =
            server.handle_udp(&pkts1[0], &ep, 2_000, &[0x71; 32])
        else {
            panic!("expected cookie reply");
        };

        // 3. Client opens Cookie Reply and immediately sends Type 1 with valid mac2!
        let (retry_udp, _) = client.handle_udp(&cookie_reply, 2_000, 100, &[0x62; 32]);
        assert_eq!(retry_udp.len(), 1);

        // 4. Server accepts handshake and replies with Type 2 Response
        let UdpOutcome::Reply(hs_resp) =
            server.handle_udp(&retry_udp[0], &ep, 2_000, &[0x72; 32])
        else {
            panic!("expected handshake response");
        };

        // 4b. A response that does not open (late, or made by someone else) changes nothing: the
        // handshake waiting is kept for the right one
        let mut forged = hs_resp.clone();
        forged[20] ^= 0x01;
        assert_eq!(client.handle_udp(&forged, 2_000, 150, &[0x63; 32]), (vec![], vec![]));
        assert!(!client.is_established(2_000));

        // 5. Client consumes Type 2 and automatically flushes the queued `ping` packet!
        let (flushed_udp, _) = client.handle_udp(&hs_resp, 2_000, 200, &[0x63; 32]);
        assert_eq!(flushed_udp.len(), 1);
        assert!(client.is_established(2_000));

        // 6. Server decrypts `ping` and delivers exact inner IPv4 packet to tun!
        let UdpOutcome::ForwardToTun { packet: got_ping, .. } =
            server.handle_udp(&flushed_udp[0], &ep, 2_000, &[0; 32])
        else {
            panic!("expected ForwardToTun");
        };
        assert_eq!(got_ping, ping);

        // 7. Server sends reply back through tunnel -> Client delivers to tun!
        let pong = make_ipv4_udp([192, 168, 50, 5], [10, 99, 0, 10], 12345, b"welcome-home");
        let (_, wire_pong) = server.encapsulate_from_tun(&pong, 2_001).unwrap();
        let (_, cli_tun) = client.handle_udp(&wire_pong, 2_001, 0, &[0; 32]);
        assert_eq!(cli_tun, vec![pong]);

        // 8. A packet from where the server may not send (not in AllowedIPs) is dropped
        let stray = make_ipv4_udp([8, 8, 8, 8], [10, 99, 0, 10], 53, b"not-the-office");
        let (_, wire_stray) = server.encapsulate_from_tun(&stray, 2_002).unwrap();
        let (_, cli_tun) = client.handle_udp(&wire_stray, 2_002, 0, &[0; 32]);
        assert!(cli_tun.is_empty());

        // 9. Data came and nothing went back: one passive keepalive after KEEPALIVE_TIMEOUT
        assert!(client.tick(2_005, 0, &[0x64; 32]).is_empty(), "not yet");
        assert_eq!(client.tick(2_012, 0, &[0x64; 32]).len(), 1, "the passive keepalive");
        assert!(client.tick(2_030, 0, &[0x64; 32]).is_empty(), "once, not every 10 s");

        // 10. The server lost the session (restarted, its settings changed): data goes and nothing
        // comes back; after KEEPALIVE + REKEY_TIMEOUT a new handshake, not at the next rekey
        assert_eq!(client.send_from_tun(&ping, 2_040, 0, &[0x65; 32]).len(), 1, "data, with the old session");
        assert!(client.tick(2_054, 0, &[0x66; 32]).is_empty(), "14 s: not yet");
        let again = client.tick(2_055, 0, &[0x66; 32]);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0][0], 1, "a Handshake Initiation");
    }

    /// WireGuard's default: no persistent keepalive unless the file asks; the keys never shown.
    #[test]
    fn keepalive_is_off_unless_asked_and_keys_are_never_shown() {
        let key = crate::conf::encode_key(&[0x25; 32]);
        let text = format!("[Interface]\nPrivateKey = {key}\nAddress = 10.99.0.10/32\n[Peer]\nPublicKey = {key}\nAllowedIPs = 10.99.0.0/24\nEndpoint = 203.0.113.1:51820\n");
        let c = ClientConfig::parse(&text).unwrap();
        assert_eq!(c.persistent_keepalive, 0);
        let shown = format!("{c:?}");
        assert!(!shown.contains(&key) && !shown.contains("private_key") && !shown.contains("psk"), "{shown}");
        let c = ClientConfig::parse(&text.replace("[Peer]\n", "[Peer]\nPersistentKeepalive = 25\n")).unwrap();
        assert_eq!(c.persistent_keepalive, 25);
    }
}
