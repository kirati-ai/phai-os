//! `phai-vpn`: Phai's office VPN (`ทางเข้าออฟฟิศ · Phai VPN`, `docs/vpn.md`, blueprint 7.1
//! decisions 51 and 55), written from the WireGuard protocol specification (*WireGuard: Next
//! Generation Kernel Network Tunnel*, Jason A. Donenfeld, sections 5.4–5.5), Noise Protocol
//! Framework revision 34 (`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`), BLAKE2s (RFC 7693), X25519
//! (RFC 7748), ChaCha20-Poly1305 (RFC 8439), XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha) and the
//! IPsec anti-replay window (RFC 6479).
//!
//! Phase วพ1–วพ3 provides the wire protocol, cookie DoS mitigation, anti-replay window,
//! Cryptokey Routing, inside-tunnel TLS 1.3 login gate (`locked` vs `unlocked` per Phai Directory
//! account, plus TOTP RFC 6238), `/etc/phai/vpn.conf` and WireGuard client `.conf` support, and
//! the Linux `/dev/net/tun` + `NETLINK_ROUTE` non-root daemon (`phai-vpn`).

#![deny(unsafe_code)]

/// Writes a secret (a key, the devices' PSKs, a TOTP secret) so that no one else can read it at any
/// moment: a new file made with `mode` from the start (never the umask's 0644 first), given to root and
/// `group` (the daemon's), then put in place by rename; a link where the new file would go is refused.
#[cfg(unix)]
pub fn write_secret(path: &str, bytes: &[u8], mode: u32, group: Option<u32>) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = format!("{path}.new");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    if let Some(g) = group {
        std::os::unix::fs::chown(&tmp, Some(0), Some(g))?;
    }
    std::fs::rename(&tmp, path)
}

/// The group of the daemon's own user `phai-vpn`, once it has run (None before: `serve` gives its
/// files to it when it starts).
#[cfg(unix)]
pub fn vpn_group() -> Option<u32> {
    let text = std::fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 2 && f[0] == "phai-vpn").then(|| f[2].parse().ok())?
    })
}

pub mod client;
pub mod conf;
pub mod engine;
pub mod gate;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod replay;
pub mod rtnetlink;
pub mod totp;
pub mod wire;

/// Default UDP port of WireGuard and Phai VPN.
pub const DEFAULT_PORT: u16 = 51820;

/// Inside-tunnel HTTPS port of the session sign-in gate (`https://10.99.0.1:8443/`).
pub const GATE_PORT: u16 = 8443;

/// Default MTU on `phai-vpn0` (leaves 80 bytes for IPv6 + UDP + WireGuard framing).
pub const DEFAULT_MTU: usize = 1420;

/// WireGuard timer and counter limits (whitepaper section 6.1).
pub const REKEY_AFTER_MESSAGES: u64 = 1u64 << 60;
pub const REJECT_AFTER_MESSAGES: u64 = u64::MAX - (1u64 << 13);
pub const REKEY_AFTER_TIME_SECS: u64 = 120;
pub const REJECT_AFTER_TIME_SECS: u64 = 180;
pub const REKEY_TIMEOUT_SECS: u64 = 5;
pub const KEEPALIVE_TIMEOUT_SECS: u64 = 10;
pub const COOKIE_REFRESH_SECS: u64 = 120;
pub const MIN_HANDSHAKE_INTERVAL_SECS: u64 = 5;

/// Constant-time byte equality: compares every byte regardless of where a mismatch lies.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Constant-time check for an all-zero slice (used to reject low-order X25519 outputs).
pub(crate) fn ct_is_zero(a: &[u8]) -> bool {
    a.iter().fold(0u8, |acc, &x| acc | x) == 0
}

/// TAI64N timestamp (12 bytes, big-endian, <https://cr.yp.to/libtai/tai64.html>):
/// 8-byte TAI64 second label (`2^62 + unix_secs + 10`) followed by 4-byte nanoseconds whitened to
/// ~16 ms steps (WireGuard whitepaper 5.4.2) so fine clock jitter is not leaked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tai64n(pub [u8; 12]);

impl Tai64n {
    pub const ZERO: Tai64n = Tai64n([0u8; 12]);

    /// Builds a whitened TAI64N timestamp from Unix seconds and nanoseconds.
    pub fn from_unix(unix_secs: u64, nanos: u32) -> Tai64n {
        let tai_secs = 0x4000_0000_0000_000au64.wrapping_add(unix_secs);
        let whitened_nanos = (nanos.min(999_999_999)) & !0x00ff_ffff;
        let mut out = [0u8; 12];
        out[..8].copy_from_slice(&tai_secs.to_be_bytes());
        out[8..12].copy_from_slice(&whitened_nanos.to_be_bytes());
        Tai64n(out)
    }

    /// Returns a timestamp strictly greater than `prev`, bumping the whitened nanosecond step (or
    /// second) when two handshakes happen in the same 16 ms window on the initiator.
    pub fn next_after(unix_secs: u64, nanos: u32, prev: Tai64n) -> Tai64n {
        let candidate = Tai64n::from_unix(unix_secs, nanos);
        if candidate > prev {
            return candidate;
        }
        let mut secs = u64::from_be_bytes([
            prev.0[0], prev.0[1], prev.0[2], prev.0[3],
            prev.0[4], prev.0[5], prev.0[6], prev.0[7],
        ]);
        let mut ns = u32::from_be_bytes([prev.0[8], prev.0[9], prev.0[10], prev.0[11]]);
        ns = ns.wrapping_add(0x0100_0000);
        if ns >= 1_000_000_000 {
            ns = 0;
            secs = secs.saturating_add(1);
        }
        let mut out = [0u8; 12];
        out[..8].copy_from_slice(&secs.to_be_bytes());
        out[8..12].copy_from_slice(&ns.to_be_bytes());
        Tai64n(out)
    }
}

#[cfg(test)]
mod fuzz_tests {
    use std::collections::HashSet;

    use phai_crypto::x25519;

    use crate::conf::{decode_key, encode_key, DeviceConfig, Ipv4Net, VpnConfig};
    use crate::engine::{UdpOutcome, VpnEngine};
    use crate::totp::base32_decode;
    use crate::wire::{
        build_initiation, consume_response, inner_ip_total_len, open_cookie_reply, seal_transport,
        verify_mac1,
    };
    use crate::{Tai64n, DEFAULT_MTU};

    fn next_u64(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[test]
    fn mutated_wire_packets_and_configs_never_panic() {
        let srv_priv = [0x11; 32];
        let cli_priv = [0x22; 32];
        let psk = [0x33; 32];
        let mut cfg = VpnConfig::default();
        cfg.devices.push(DeviceConfig {
            name: "somchai-laptop".into(),
            user: "somchai".into(),
            public_key: x25519::public(&cli_priv),
            psk,
            ip: [10, 99, 0, 10],
            lan: None,
            auth: None,
            created: "2026-12-13".into(),
        });
        let mut allowed = HashSet::new();
        allowed.insert("somchai".to_string());
        let mut eng = VpnEngine::new(
            srv_priv,
            [0x44; 32],
            cfg.clone(),
            vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }],
            allowed,
            1_000,
        );
        let srv_pub = eng.server_public_key();
        let ts = Tai64n::from_unix(1_797_120_000, 0);
        let (init, st) = build_initiation(&cli_priv, &srv_pub, &[0x55; 32], 1, ts, None).unwrap();
        let resp = match eng.handle_udp(&init, &[203, 0, 113, 1, 0xc0, 0], 1_000, &[0x66; 32]) {
            UdpOutcome::Reply(r) => r,
            _ => panic!("seed handshake"),
        };
        let mut sess = consume_response(st, &psk, &resp, 1_000).unwrap();
        let mut ipv4 = vec![0u8; 40];
        ipv4[0] = 0x45;
        ipv4[3] = 40;
        ipv4[8] = 64;
        ipv4[9] = 6;
        ipv4[12..16].copy_from_slice(&[10, 99, 0, 10]);
        ipv4[16..20].copy_from_slice(&[10, 99, 0, 1]);
        ipv4[22..24].copy_from_slice(&8443u16.to_be_bytes());
        let data = seal_transport(&mut sess, &ipv4, DEFAULT_MTU, 1_001).unwrap();
        let conf_seed = cfg.to_text().into_bytes();
        let seeds: Vec<Vec<u8>> = vec![
            Vec::new(),
            init.to_vec(),
            resp,
            data,
            ipv4,
            conf_seed.clone(),
            encode_key(&[0xab; 32]).into_bytes(),
        ];

        let mut rng = 0x5048_4149_5650_4e31u64;
        for iter in 0..2_000usize {
            let mut buf = seeds[iter % seeds.len()].clone();
            let edits = (next_u64(&mut rng) % 6) + 1;
            for _ in 0..edits {
                match next_u64(&mut rng) % 4 {
                    0 if !buf.is_empty() => {
                        let i = (next_u64(&mut rng) as usize) % buf.len();
                        buf[i] ^= 1u8 << (next_u64(&mut rng) % 8);
                    }
                    1 if !buf.is_empty() => {
                        let i = (next_u64(&mut rng) as usize) % buf.len();
                        buf.remove(i);
                    }
                    2 if buf.len() < 2048 => {
                        let i = (next_u64(&mut rng) as usize) % (buf.len() + 1);
                        buf.insert(i, next_u64(&mut rng) as u8);
                    }
                    _ => {
                        let n = (next_u64(&mut rng) as usize) % (buf.len() + 1);
                        buf.truncate(n);
                    }
                }
            }
            let _ = inner_ip_total_len(&buf);
            let _ = verify_mac1(&srv_pub, &buf);
            let _ = open_cookie_reply(&srv_pub, 1, &[0x22; 16], &buf);
            let _ = eng.handle_udp(&buf, &[203, 0, 113, 1, 0xc0, 0], 1_020 + (iter as u64), &[0x77; 32]);
            let _ = eng.encapsulate_from_tun(&buf, 1_020 + (iter as u64));
            let s = String::from_utf8_lossy(&buf);
            if let Ok(parsed) = VpnConfig::parse(&s) {
                let text = parsed.to_text();
                assert_eq!(VpnConfig::parse(&text).ok().as_ref(), Some(&parsed));
            }
            let _ = decode_key(&s);
            let _ = base32_decode(&s);
        }
    }
}
