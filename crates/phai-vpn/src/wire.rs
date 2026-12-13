//! WireGuard wire messages and `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` state machines, from the
//! WireGuard specification (Donenfeld, sections 5.4 and 5.5).
//!
//! Message types on UDP:
//! - Type 1 (`148` bytes): Handshake Initiation
//! - Type 2 (`92` bytes): Handshake Response
//! - Type 3 (`64` bytes): Cookie Reply (sent under load when `mac2` is absent or stale)
//! - Type 4 (`>= 32` bytes): Transport Data (or 32-byte authenticated keepalive when empty)

use phai_crypto::blake2s::{self, Blake2s};
use phai_crypto::{chacha, x25519};

use crate::replay::ReplayWindow;
use crate::{
    ct_eq, ct_is_zero, Tai64n, COOKIE_REFRESH_SECS, DEFAULT_MTU, REJECT_AFTER_MESSAGES,
    REJECT_AFTER_TIME_SECS,
};

pub const CONSTRUCTION: &[u8] = b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
pub const IDENTIFIER: &[u8] = b"WireGuard v1 zx2c4 Jason@zx2c4.com";
pub const LABEL_MAC1: &[u8] = b"mac1----";
pub const LABEL_COOKIE: &[u8] = b"cookie--";

pub const INITIATION_LEN: usize = 148;
pub const RESPONSE_LEN: usize = 92;
pub const COOKIE_REPLY_LEN: usize = 64;
pub const TRANSPORT_OVERHEAD: usize = 32; // 16-byte header + 16-byte Poly1305 tag

fn hash2(a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut h = Blake2s::new();
    h.update(a);
    h.update(b);
    h.finish32()
}

/// WireGuard AEAD nonce: 4 zero bytes followed by 64-bit little-endian counter (Noise 5.1).
fn aead_seal(key: &[u8; 32], counter: u64, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&counter.to_le_bytes());
    chacha::seal(key, &nonce, aad, plain)
}

fn aead_open(key: &[u8; 32], counter: u64, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&counter.to_le_bytes());
    chacha::open(key, &nonce, aad, sealed)
}

/// Key for `mac1` sent *to* a receiver with static public key `receiver_pub`.
pub fn mac1_key(receiver_pub: &[u8; 32]) -> [u8; 32] {
    hash2(LABEL_MAC1, receiver_pub)
}

/// Key for `Cookie Reply` (Type 3) sent *by* a responder with static public key `sender_pub`.
pub fn cookie_key(sender_pub: &[u8; 32]) -> [u8; 32] {
    hash2(LABEL_COOKIE, sender_pub)
}

/// Verifies `mac1` on an incoming Type 1 (148-byte) or Type 2 (92-byte) packet addressed to
/// `local_static_pub`. Returns `(mac1, mac2_offset)` when valid; invalid packets return `None`
/// and MUST be dropped silently without replying.
pub fn verify_mac1(local_static_pub: &[u8; 32], packet: &[u8]) -> Option<([u8; 16], usize)> {
    let mac1_off = match (packet.first().copied(), packet.len()) {
        (Some(1), INITIATION_LEN) => 116,
        (Some(2), RESPONSE_LEN) => 60,
        _ => return None,
    };
    let key = mac1_key(local_static_pub);
    let want = blake2s::mac16(&key, &packet[..mac1_off]);
    let got = &packet[mac1_off..mac1_off + 16];
    if !ct_eq(&want, got) {
        return None;
    }
    Some((want, mac1_off + 16))
}

/// Rotating secret `R_m` for stateless cookie DoS protection (whitepaper 5.4.7).
pub struct CookieProtector {
    local_static_pub: [u8; 32],
    secret: [u8; 32],
    rotated_at: u64,
}

impl Drop for CookieProtector {
    fn drop(&mut self) {
        self.secret.fill(0);
    }
}

impl CookieProtector {
    pub fn new(local_static_pub: [u8; 32], initial_secret: [u8; 32], now_secs: u64) -> CookieProtector {
        CookieProtector { local_static_pub, secret: initial_secret, rotated_at: now_secs }
    }

    /// Rotates the cookie secret when 120 seconds have elapsed, deriving a new unpredictable
    /// secret from `entropy` mixed with the old secret.
    pub fn maybe_rotate(&mut self, now_secs: u64, entropy: &[u8; 32]) {
        if now_secs.saturating_sub(self.rotated_at) >= COOKIE_REFRESH_SECS {
            self.secret = blake2s::hmac(&self.secret, entropy);
            self.rotated_at = now_secs;
        }
    }

    /// Computes the 16-byte cookie `tau = MAC(R_m, endpoint)` for a peer's IP + UDP port bytes.
    pub fn cookie_for(&self, endpoint: &[u8]) -> [u8; 16] {
        blake2s::mac16(&self.secret, endpoint)
    }

    /// Verifies `mac2` on a Type 1 or Type 2 packet whose `mac1` has already passed.
    pub fn verify_mac2(&self, packet: &[u8], mac2_off: usize, endpoint: &[u8]) -> bool {
        if packet.len() != mac2_off + 16 {
            return false;
        }
        let cookie = self.cookie_for(endpoint);
        let want = blake2s::mac16(&cookie, &packet[..mac2_off]);
        ct_eq(&want, &packet[mac2_off..mac2_off + 16])
    }

    /// Builds a 64-byte Type 3 `Cookie Reply` message when under load and `mac2` failed.
    pub fn make_cookie_reply(
        &self,
        trigger_sender_index: u32,
        trigger_mac1: &[u8; 16],
        endpoint: &[u8],
        nonce: &[u8; 24],
    ) -> [u8; COOKIE_REPLY_LEN] {
        let mut cookie = self.cookie_for(endpoint);
        let key = cookie_key(&self.local_static_pub);
        let sealed = chacha::xseal(&key, nonce, trigger_mac1, &cookie);
        cookie.fill(0);
        let mut out = [0u8; COOKIE_REPLY_LEN];
        out[0] = 3;
        out[4..8].copy_from_slice(&trigger_sender_index.to_le_bytes());
        out[8..32].copy_from_slice(nonce);
        out[32..64].copy_from_slice(&sealed);
        out
    }
}

/// Opens a 64-byte Type 3 `Cookie Reply` from a peer with `responder_static_pub`, authenticating
/// against `last_sent_mac1` and checking `receiver_index == expected_index`.
pub fn open_cookie_reply(
    responder_static_pub: &[u8; 32],
    expected_index: u32,
    last_sent_mac1: &[u8; 16],
    packet: &[u8],
) -> Option<[u8; 16]> {
    if packet.len() != COOKIE_REPLY_LEN || packet[0] != 3 {
        return None;
    }
    let recv_idx = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
    if recv_idx != expected_index {
        return None;
    }
    let nonce: [u8; 24] = packet[8..32].try_into().ok()?;
    let key = cookie_key(responder_static_pub);
    let plain = chacha::xopen(&key, &nonce, last_sent_mac1, &packet[32..64])?;
    plain.as_slice().try_into().ok()
}

/// In-flight initiator state waiting for a Type 2 Handshake Response. Clone, so a response that
/// does not open (late, or made by someone else) leaves the state for the right one.
#[derive(Clone)]
pub struct InitiatorHandshake {
    pub sender_index: u32,
    ephemeral_priv: [u8; 32],
    static_priv: [u8; 32],
    static_pub: [u8; 32],
    ck: [u8; 32],
    h: [u8; 32],
    pub last_mac1: [u8; 16],
}

impl Drop for InitiatorHandshake {
    fn drop(&mut self) {
        self.ephemeral_priv.fill(0);
        self.static_priv.fill(0);
        self.ck.fill(0);
    }
}

/// Decoded outer layer of a Type 1 Initiation after `mac1` and `ss_es` pass, revealing the
/// initiator's static public key so the responder can look up the peer in $O(1)$ before `ss_ss`.
pub struct PartialInitiation {
    pub initiator_index: u32,
    pub initiator_static_pub: [u8; 32],
    initiator_ephemeral_pub: [u8; 32],
    encrypted_timestamp: [u8; 28],
    ck: [u8; 32],
    h: [u8; 32],
}

impl Drop for PartialInitiation {
    fn drop(&mut self) {
        self.ck.fill(0);
    }
}

/// Established symmetric transport session keys between two peers (whitepaper 5.4.5).
pub struct SessionKeys {
    pub local_index: u32,
    pub remote_index: u32,
    send_key: [u8; 32],
    recv_key: [u8; 32],
    pub send_counter: u64,
    pub replay: ReplayWindow,
    pub created_at: u64,
    /// True once key confirmation is complete (always true for initiator; becomes true for
    /// responder upon receiving the first authenticated Type 4 packet under `recv_key`).
    pub confirmed: bool,
}

impl Drop for SessionKeys {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl SessionKeys {
    /// Wipes both direction keys and invalidates the session immediately.
    pub fn zeroize(&mut self) {
        self.send_key.fill(0);
        self.recv_key.fill(0);
        self.send_counter = REJECT_AFTER_MESSAGES;
        self.confirmed = false;
    }

    pub fn is_expired(&self, now_secs: u64) -> bool {
        now_secs.saturating_sub(self.created_at) >= REJECT_AFTER_TIME_SECS
            || self.send_counter >= REJECT_AFTER_MESSAGES
    }
}

/// Creates a 148-byte Type 1 Handshake Initiation (whitepaper 5.4.2).
pub fn build_initiation(
    initiator_static_priv: &[u8; 32],
    responder_static_pub: &[u8; 32],
    ephemeral_priv: &[u8; 32],
    sender_index: u32,
    timestamp: Tai64n,
    cookie: Option<&[u8; 16]>,
) -> Option<([u8; INITIATION_LEN], InitiatorHandshake)> {
    let s_i_pub = x25519::public(initiator_static_priv);
    let e_i_pub = x25519::public(ephemeral_priv);

    let mut ck = Blake2s::digest(CONSTRUCTION);
    let h0 = hash2(&ck, IDENTIFIER);
    let mut h = hash2(&h0, responder_static_pub);

    ck = blake2s::kdf1(&ck, &e_i_pub);
    h = hash2(&h, &e_i_pub);

    let mut ss_es = x25519::x25519(ephemeral_priv, responder_static_pub);
    if ct_is_zero(&ss_es) {
        ck.fill(0);
        return None;
    }
    let (next_ck, mut k1) = blake2s::kdf2(&ck, &ss_es);
    ck = next_ck;
    ss_es.fill(0);

    let enc_static = aead_seal(&k1, 0, &h, &s_i_pub);
    k1.fill(0);
    h = hash2(&h, &enc_static);

    let mut ss_ss = x25519::x25519(initiator_static_priv, responder_static_pub);
    if ct_is_zero(&ss_ss) {
        ck.fill(0);
        return None;
    }
    let (next_ck, mut k2) = blake2s::kdf2(&ck, &ss_ss);
    ck = next_ck;
    ss_ss.fill(0);

    let enc_ts = aead_seal(&k2, 0, &h, &timestamp.0);
    k2.fill(0);
    h = hash2(&h, &enc_ts);

    let mut msg = [0u8; INITIATION_LEN];
    msg[0] = 1;
    msg[4..8].copy_from_slice(&sender_index.to_le_bytes());
    msg[8..40].copy_from_slice(&e_i_pub);
    msg[40..88].copy_from_slice(&enc_static);
    msg[88..116].copy_from_slice(&enc_ts);

    let m1 = blake2s::mac16(&mac1_key(responder_static_pub), &msg[..116]);
    msg[116..132].copy_from_slice(&m1);
    if let Some(c) = cookie {
        let m2 = blake2s::mac16(c, &msg[..132]);
        msg[132..148].copy_from_slice(&m2);
    }

    let state = InitiatorHandshake {
        sender_index,
        ephemeral_priv: *ephemeral_priv,
        static_priv: *initiator_static_priv,
        static_pub: s_i_pub,
        ck,
        h,
        last_mac1: m1,
    };
    Some((msg, state))
}

/// Stage 1 of Responder reading Type 1 (`mac1` MUST already have been verified): decrypts the
/// initiator's static public key so the caller can look up the peer before doing `ss_ss`.
pub fn parse_initiation_static(
    responder_static_priv: &[u8; 32],
    responder_static_pub: &[u8; 32],
    packet: &[u8],
) -> Option<PartialInitiation> {
    if packet.len() != INITIATION_LEN || packet[0] != 1 {
        return None;
    }
    let initiator_index = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
    let e_i_pub: [u8; 32] = packet[8..40].try_into().ok()?;
    let enc_static = &packet[40..88];
    let encrypted_timestamp: [u8; 28] = packet[88..116].try_into().ok()?;

    let mut ck = Blake2s::digest(CONSTRUCTION);
    let h0 = hash2(&ck, IDENTIFIER);
    let mut h = hash2(&h0, responder_static_pub);

    ck = blake2s::kdf1(&ck, &e_i_pub);
    h = hash2(&h, &e_i_pub);

    let mut ss_es = x25519::x25519(responder_static_priv, &e_i_pub);
    if ct_is_zero(&ss_es) {
        ck.fill(0);
        return None;
    }
    let (next_ck, mut k1) = blake2s::kdf2(&ck, &ss_es);
    ck = next_ck;
    ss_es.fill(0);

    let s_i_vec = aead_open(&k1, 0, &h, enc_static)?;
    k1.fill(0);
    let initiator_static_pub: [u8; 32] = s_i_vec.as_slice().try_into().ok()?;
    h = hash2(&h, enc_static);

    Some(PartialInitiation {
        initiator_index,
        initiator_static_pub,
        initiator_ephemeral_pub: e_i_pub,
        encrypted_timestamp,
        ck,
        h,
    })
}

/// Stage 2 of Responder reading Type 1: verifies `ss_ss` and decrypts the TAI64N timestamp.
/// If `precomputed_ss` is `None`, computes `X25519(responder_static_priv, initiator_static_pub)`.
pub fn verify_initiation_timestamp(
    mut partial: PartialInitiation,
    responder_static_priv: &[u8; 32],
    precomputed_ss: Option<&[u8; 32]>,
) -> Option<(Tai64n, VerifiedInitiation)> {
    let mut ss_ss = match precomputed_ss {
        Some(s) => *s,
        None => x25519::x25519(responder_static_priv, &partial.initiator_static_pub),
    };
    if ct_is_zero(&ss_ss) {
        return None;
    }
    let (next_ck, mut k2) = blake2s::kdf2(&partial.ck, &ss_ss);
    partial.ck = next_ck;
    ss_ss.fill(0);

    let ts_vec = aead_open(&k2, 0, &partial.h, &partial.encrypted_timestamp)?;
    k2.fill(0);
    let ts_bytes: [u8; 12] = ts_vec.as_slice().try_into().ok()?;
    let h = hash2(&partial.h, &partial.encrypted_timestamp);
    let ck = partial.ck;
    let verified = VerifiedInitiation {
        initiator_index: partial.initiator_index,
        initiator_static_pub: partial.initiator_static_pub,
        initiator_ephemeral_pub: partial.initiator_ephemeral_pub,
        ck,
        h,
    };
    Some((Tai64n(ts_bytes), verified))
}

/// Authenticated Type 1 state ready for [`build_response`].
pub struct VerifiedInitiation {
    pub initiator_index: u32,
    pub initiator_static_pub: [u8; 32],
    initiator_ephemeral_pub: [u8; 32],
    ck: [u8; 32],
    h: [u8; 32],
}

impl Drop for VerifiedInitiation {
    fn drop(&mut self) {
        self.ck.fill(0);
    }
}

/// Builds a 92-byte Type 2 Handshake Response and derives the responder's unconfirmed
/// [`SessionKeys`] (whitepaper 5.4.3 and 5.4.5).
pub fn build_response(
    verified: VerifiedInitiation,
    responder_ephemeral_priv: &[u8; 32],
    responder_index: u32,
    psk: &[u8; 32],
    cookie: Option<&[u8; 16]>,
    now_secs: u64,
) -> Option<([u8; RESPONSE_LEN], [u8; 16], SessionKeys)> {
    let e_r_pub = x25519::public(responder_ephemeral_priv);
    let mut ck = blake2s::kdf1(&verified.ck, &e_r_pub);
    let mut h = hash2(&verified.h, &e_r_pub);

    let mut ss_ee = x25519::x25519(responder_ephemeral_priv, &verified.initiator_ephemeral_pub);
    if ct_is_zero(&ss_ee) {
        ck.fill(0);
        return None;
    }
    ck = blake2s::kdf1(&ck, &ss_ee);
    ss_ee.fill(0);

    let mut ss_se = x25519::x25519(responder_ephemeral_priv, &verified.initiator_static_pub);
    if ct_is_zero(&ss_se) {
        ck.fill(0);
        return None;
    }
    ck = blake2s::kdf1(&ck, &ss_se);
    ss_se.fill(0);

    let (next_ck, mut tau, mut k3) = blake2s::kdf3(&ck, psk);
    ck = next_ck;
    h = hash2(&h, &tau);
    tau.fill(0);

    let enc_empty = aead_seal(&k3, 0, &h, &[]);
    k3.fill(0);
    h = hash2(&h, &enc_empty);
    let _ = h;

    let mut msg = [0u8; RESPONSE_LEN];
    msg[0] = 2;
    msg[4..8].copy_from_slice(&responder_index.to_le_bytes());
    msg[8..12].copy_from_slice(&verified.initiator_index.to_le_bytes());
    msg[12..44].copy_from_slice(&e_r_pub);
    msg[44..60].copy_from_slice(&enc_empty);

    let m1 = blake2s::mac16(&mac1_key(&verified.initiator_static_pub), &msg[..60]);
    msg[60..76].copy_from_slice(&m1);
    if let Some(c) = cookie {
        let m2 = blake2s::mac16(c, &msg[..76]);
        msg[76..92].copy_from_slice(&m2);
    }

    // (T_i^send, T_i^recv) = KDF2(C, empty); responder receives T_i^send and sends T_i^recv.
    let (mut t_i_send, mut t_i_recv) = blake2s::kdf2(&ck, &[]);
    ck.fill(0);
    let session = SessionKeys {
        local_index: responder_index,
        remote_index: verified.initiator_index,
        send_key: t_i_recv,
        recv_key: t_i_send,
        send_counter: 0,
        replay: ReplayWindow::new(),
        created_at: now_secs,
        confirmed: false,
    };
    t_i_send.fill(0);
    t_i_recv.fill(0);
    Some((msg, m1, session))
}

/// Initiator consumes a 92-byte Type 2 Handshake Response and derives confirmed [`SessionKeys`].
pub fn consume_response(
    state: InitiatorHandshake,
    psk: &[u8; 32],
    packet: &[u8],
    now_secs: u64,
) -> Option<SessionKeys> {
    if packet.len() != RESPONSE_LEN || packet[0] != 2 {
        return None;
    }
    verify_mac1(&state.static_pub, packet)?;
    let responder_index = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
    let receiver_index = u32::from_le_bytes([packet[8], packet[9], packet[10], packet[11]]);
    if receiver_index != state.sender_index {
        return None;
    }
    let e_r_pub: [u8; 32] = packet[12..44].try_into().ok()?;
    let enc_empty = &packet[44..60];

    let mut ck = blake2s::kdf1(&state.ck, &e_r_pub);
    let mut h = hash2(&state.h, &e_r_pub);

    let mut ss_ee = x25519::x25519(&state.ephemeral_priv, &e_r_pub);
    if ct_is_zero(&ss_ee) {
        ck.fill(0);
        return None;
    }
    ck = blake2s::kdf1(&ck, &ss_ee);
    ss_ee.fill(0);

    let mut ss_se = x25519::x25519(&state.static_priv, &e_r_pub);
    if ct_is_zero(&ss_se) {
        ck.fill(0);
        return None;
    }
    ck = blake2s::kdf1(&ck, &ss_se);
    ss_se.fill(0);

    let (next_ck, mut tau, mut k3) = blake2s::kdf3(&ck, psk);
    ck = next_ck;
    h = hash2(&h, &tau);
    tau.fill(0);

    let plain = aead_open(&k3, 0, &h, enc_empty)?;
    k3.fill(0);
    if !plain.is_empty() {
        ck.fill(0);
        return None;
    }

    let (mut t_i_send, mut t_i_recv) = blake2s::kdf2(&ck, &[]);
    ck.fill(0);
    let session = SessionKeys {
        local_index: state.sender_index,
        remote_index: responder_index,
        send_key: t_i_send,
        recv_key: t_i_recv,
        send_counter: 0,
        replay: ReplayWindow::new(),
        created_at: now_secs,
        confirmed: true,
    };
    t_i_send.fill(0);
    t_i_recv.fill(0);
    Some(session)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Malformed,
    WrongIndex,
    Expired,
    Unconfirmed,
    Replay,
    BadMac,
    BadInnerIp,
}

/// Encrypts an inner IPv4/IPv6 packet (or an empty slice for a 32-byte authenticated keepalive)
/// into a Type 4 WireGuard transport packet, zero-padded to a 16-byte boundary (capped at `mtu`).
pub fn seal_transport(
    session: &mut SessionKeys,
    inner_ip: &[u8],
    mtu: usize,
    now_secs: u64,
) -> Result<Vec<u8>, TransportError> {
    if !session.confirmed {
        return Err(TransportError::Unconfirmed);
    }
    if session.is_expired(now_secs) {
        return Err(TransportError::Expired);
    }
    let counter = session.send_counter;
    session.send_counter = session.send_counter.saturating_add(1);

    let padded_len = if inner_ip.is_empty() {
        0
    } else {
        let cap = mtu.max(inner_ip.len()).max(DEFAULT_MTU.min(inner_ip.len()));
        let rem = inner_ip.len() % 16;
        let next16 = if rem == 0 { inner_ip.len() } else { inner_ip.len() + (16 - rem) };
        if inner_ip.len() <= mtu { next16.min(mtu) } else { cap }
    };
    let mut padded = vec![0u8; padded_len];
    padded[..inner_ip.len()].copy_from_slice(inner_ip);

    let sealed = aead_seal(&session.send_key, counter, &[], &padded);
    let mut out = Vec::with_capacity(16 + sealed.len());
    out.extend_from_slice(&[4, 0, 0, 0]);
    out.extend_from_slice(&session.remote_index.to_le_bytes());
    out.extend_from_slice(&counter.to_le_bytes());
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Decrypts and authenticates a Type 4 packet, updates the RFC 6479 replay window, confirms the
/// responder's session key on first valid receipt, and strips WireGuard padding using the inner
/// IPv4/IPv6 header length. Returns `Ok(None)` for an empty keepalive packet.
pub fn open_transport(
    session: &mut SessionKeys,
    packet: &[u8],
    now_secs: u64,
) -> Result<Option<Vec<u8>>, TransportError> {
    if packet.len() < TRANSPORT_OVERHEAD || packet[0] != 4 {
        return Err(TransportError::Malformed);
    }
    if now_secs.saturating_sub(session.created_at) >= REJECT_AFTER_TIME_SECS {
        return Err(TransportError::Expired);
    }
    let recv_idx = u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]);
    if recv_idx != session.local_index {
        return Err(TransportError::WrongIndex);
    }
    let counter = u64::from_le_bytes([
        packet[8], packet[9], packet[10], packet[11],
        packet[12], packet[13], packet[14], packet[15],
    ]);
    if !session.replay.would_accept(counter) {
        return Err(TransportError::Replay);
    }
    let mut plain = aead_open(&session.recv_key, counter, &[], &packet[16..])
        .ok_or(TransportError::BadMac)?;
    if !session.replay.mark(counter) {
        return Err(TransportError::Replay);
    }
    session.confirmed = true;
    if plain.is_empty() {
        return Ok(None);
    }
    let ip_len = inner_ip_total_len(&plain).ok_or(TransportError::BadInnerIp)?;
    plain.truncate(ip_len);
    Ok(Some(plain))
}

/// Validates and returns the true byte length of an inner IPv4 or IPv6 packet inside a padded
/// WireGuard payload.
pub fn inner_ip_total_len(buf: &[u8]) -> Option<usize> {
    let first = *buf.first()?;
    match first >> 4 {
        4 => {
            if buf.len() < 20 {
                return None;
            }
            let ihl = ((first & 0x0f) as usize) * 4;
            let total = u16::from_be_bytes([buf[2], buf[3]]) as usize;
            if ihl < 20 || total < ihl || total > buf.len() {
                return None;
            }
            Some(total)
        }
        6 => {
            if buf.len() < 40 {
                return None;
            }
            let payload = u16::from_be_bytes([buf[4], buf[5]]) as usize;
            let total = 40usize.checked_add(payload)?;
            if total > buf.len() {
                return None;
            }
            Some(total)
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Helper to build a minimal valid 28-byte IPv4 UDP packet (`src` -> `dst`).
    pub(crate) fn make_ipv4_udp(src: [u8; 4], dst: [u8; 4], dst_port: u16, payload: &[u8]) -> Vec<u8> {
        let udp_len = (8 + payload.len()) as u16;
        let total = (20 + udp_len) as u16;
        let mut pkt = Vec::with_capacity(total as usize);
        pkt.push(0x45); // IPv4, IHL=5
        pkt.push(0x00);
        pkt.extend_from_slice(&total.to_be_bytes());
        pkt.extend_from_slice(&[0, 1, 0, 0]);
        pkt.push(64); // TTL
        pkt.push(17); // UDP
        pkt.extend_from_slice(&[0, 0]); // checksum (not checked at tunnel layer)
        pkt.extend_from_slice(&src);
        pkt.extend_from_slice(&dst);
        pkt.extend_from_slice(&12345u16.to_be_bytes());
        pkt.extend_from_slice(&dst_port.to_be_bytes());
        pkt.extend_from_slice(&udp_len.to_be_bytes());
        pkt.extend_from_slice(&[0, 0]);
        pkt.extend_from_slice(payload);
        pkt
    }

    #[test]
    fn full_ikpsk2_handshake_and_transport_round_trip() {
        let s_i_priv = [0x11u8; 32];
        let s_r_priv = [0x22u8; 32];
        let s_r_pub = x25519::public(&s_r_priv);
        let e_i_priv = [0x33u8; 32];
        let e_r_priv = [0x44u8; 32];
        let psk = [0x55u8; 32];
        let ts = Tai64n::from_unix(1_797_120_000, 123_456_789);

        let (init_pkt, init_state) =
            build_initiation(&s_i_priv, &s_r_pub, &e_i_priv, 0x01020304, ts, None).unwrap();
        assert_eq!(init_pkt.len(), INITIATION_LEN);
        assert!(verify_mac1(&s_r_pub, &init_pkt).is_some());
        assert!(verify_mac1(&[0x99; 32], &init_pkt).is_none(), "wrong receiver key drops silently");

        let partial = parse_initiation_static(&s_r_priv, &s_r_pub, &init_pkt).unwrap();
        assert_eq!(partial.initiator_static_pub, x25519::public(&s_i_priv));
        let (got_ts, verified) = verify_initiation_timestamp(partial, &s_r_priv, None).unwrap();
        assert_eq!(got_ts, ts);

        let (resp_pkt, _m1, mut resp_sess) =
            build_response(verified, &e_r_priv, 0x0a0b0c0d, &psk, None, 1000).unwrap();
        assert_eq!(resp_pkt.len(), RESPONSE_LEN);
        assert!(!resp_sess.confirmed, "responder waits for key confirmation before sending");
        assert_eq!(
            seal_transport(&mut resp_sess, &[], DEFAULT_MTU, 1000),
            Err(TransportError::Unconfirmed)
        );

        // Wrong PSK on initiator MUST fail authentication
        let (_, bad_state) =
            build_initiation(&s_i_priv, &s_r_pub, &e_i_priv, 0x01020304, ts, None).unwrap();
        assert!(consume_response(bad_state, &[0x99; 32], &resp_pkt, 1000).is_none());

        let mut init_sess = consume_response(init_state, &psk, &resp_pkt, 1000).unwrap();
        assert!(init_sess.confirmed);

        // Send a 33-byte IPv4 UDP packet -> WireGuard pads inner payload to 48 bytes -> 48 + 32 = 80 bytes on wire
        let inner = make_ipv4_udp([10, 99, 0, 10], [10, 99, 0, 1], 53, b"phai!");
        assert_eq!(inner.len(), 33);
        let wire_pkt = seal_transport(&mut init_sess, &inner, DEFAULT_MTU, 1001).unwrap();
        assert_eq!(wire_pkt.len(), 80);

        // Responder opens packet -> strips padding back to exact 33 bytes AND confirms responder key!
        let opened = open_transport(&mut resp_sess, &wire_pkt, 1001).unwrap();
        assert_eq!(opened.as_deref(), Some(inner.as_slice()));
        assert!(resp_sess.confirmed);

        // Replay of the same wire packet is refused
        assert_eq!(open_transport(&mut resp_sess, &wire_pkt, 1001), Err(TransportError::Replay));

        // Responder can now send back (including an empty 32-byte keepalive)
        let keepalive = seal_transport(&mut resp_sess, &[], DEFAULT_MTU, 1002).unwrap();
        assert_eq!(keepalive.len(), 32);
        assert_eq!(open_transport(&mut init_sess, &keepalive, 1002), Ok(None));

        // After REJECT_AFTER_TIME_SECS (180s), both sides refuse the session
        assert_eq!(
            seal_transport(&mut init_sess, &[], DEFAULT_MTU, 1000 + REJECT_AFTER_TIME_SECS),
            Err(TransportError::Expired)
        );
    }

    #[test]
    fn cookie_reply_round_trip_under_load() {
        let s_i_priv = [0xaa; 32];
        let s_r_priv = [0xbb; 32];
        let s_r_pub = x25519::public(&s_r_priv);
        let e_i_priv = [0xcc; 32];
        let endpoint = [203, 0, 113, 45, 0xc8, 0x01]; // 203.0.113.45:51201
        let protector = CookieProtector::new(s_r_pub, [0x77; 32], 500);

        let ts1 = Tai64n::from_unix(1_797_120_100, 0);
        let (pkt1, state1) =
            build_initiation(&s_i_priv, &s_r_pub, &e_i_priv, 77, ts1, None).unwrap();
        let (m1, mac2_off) = verify_mac1(&s_r_pub, &pkt1).unwrap();
        assert!(!protector.verify_mac2(&pkt1, mac2_off, &endpoint));

        let reply = protector.make_cookie_reply(77, &m1, &endpoint, &[0x42; 24]);
        let cookie = open_cookie_reply(&s_r_pub, 77, &state1.last_mac1, &reply).unwrap();

        // Retry with the received cookie -> mac2 now passes for that endpoint (and fails for spoofed IP)
        let ts2 = Tai64n::next_after(1_797_120_100, 0, ts1);
        let (pkt2, _) =
            build_initiation(&s_i_priv, &s_r_pub, &e_i_priv, 78, ts2, Some(&cookie)).unwrap();
        let (_, mac2_off2) = verify_mac1(&s_r_pub, &pkt2).unwrap();
        assert!(protector.verify_mac2(&pkt2, mac2_off2, &endpoint));
        assert!(!protector.verify_mac2(&pkt2, mac2_off2, &[198, 51, 100, 9, 0xc8, 0x01]));
    }
}
