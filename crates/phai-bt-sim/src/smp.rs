//! The LE mouse's side of the Security Manager Protocol (Core Vol 3 Part H 3), as the responder
//! (peripheral): LE legacy pairing, Just Works, with the confirm value function c1 and the key
//! generation function s1 (2.2.3, 2.2.4) on AES-128, then the LTK it hands out (3.6).
//! LE Secure Connections is not offered: the device answers without the SC flag, so the host
//! falls back to legacy pairing, as many real mice do.

use phai_crypto::aes::Aes;

pub const PAIRING_REQUEST: u8 = 0x01;
pub const PAIRING_RESPONSE: u8 = 0x02;
pub const PAIRING_CONFIRM: u8 = 0x03;
pub const PAIRING_RANDOM: u8 = 0x04;
pub const PAIRING_FAILED: u8 = 0x05;
pub const ENCRYPTION_INFORMATION: u8 = 0x06;
pub const MASTER_IDENTIFICATION: u8 = 0x07;
pub const SECURITY_REQUEST: u8 = 0x0b;

/// Pairing Failed reasons (3.5.5).
pub const CONFIRM_VALUE_FAILED: u8 = 0x04;
pub const PAIRING_NOT_SUPPORTED: u8 = 0x05;
pub const UNSPECIFIED: u8 = 0x08;

/// IO capability NoInputNoOutput (3.5.1), AuthReq Bonding (01) without MITM or SC.
pub const IO_NO_INPUT_OUTPUT: u8 = 0x03;
pub const AUTH_BONDING: u8 = 0x01;

/// The security function e (2.2.1): AES-128 with the most significant octet first. Values here
/// are as SMP carries them (least significant octet first), so each is turned around.
pub fn e(key: &[u8; 16], plain: &[u8; 16]) -> [u8; 16] {
    let mut k = *key;
    k.reverse();
    let mut p = *plain;
    p.reverse();
    let mut c = Aes::new(&k).encrypt(&p);
    c.reverse();
    c
}

fn xor(a: &[u8; 16], b: &[u8; 16]) -> [u8; 16] {
    let mut r = [0u8; 16];
    for i in 0..16 {
        r[i] = a[i] ^ b[i];
    }
    r
}

/// c1 (2.2.3): p1 = pres || preq || rat' || iat', p2 = padding || ia || ra; all least significant
/// octet first. `preq`/`pres` are the whole 7-byte Pairing Request/Response PDUs.
#[allow(clippy::too_many_arguments)]
pub fn c1(k: &[u8; 16], r: &[u8; 16], preq: &[u8; 7], pres: &[u8; 7], iat: u8, ia: &[u8; 6], rat: u8, ra: &[u8; 6]) -> [u8; 16] {
    let mut p1 = [0u8; 16];
    p1[0] = iat;
    p1[1] = rat;
    p1[2..9].copy_from_slice(preq);
    p1[9..16].copy_from_slice(pres);
    let mut p2 = [0u8; 16];
    p2[0..6].copy_from_slice(ra);
    p2[6..12].copy_from_slice(ia);
    e(k, &xor(&e(k, &xor(r, &p1)), &p2))
}

/// s1 (2.2.4): r' = r1' || r2', the least significant 64 bits of each, r1's on top.
pub fn s1(k: &[u8; 16], r1: &[u8; 16], r2: &[u8; 16]) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[..8].copy_from_slice(&r2[..8]);
    r[8..].copy_from_slice(&r1[..8]);
    e(k, &r)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ltk {
    pub ltk: [u8; 16],
    pub ediv: u16,
    pub rand: [u8; 8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Response sent, the initiator's confirm awaited.
    WaitConfirm,
    WaitRandom,
    /// Randoms swapped; the link is to be encrypted with the STK.
    WaitEncrypt,
}

/// One pairing, as the responder.
pub struct Responder {
    state: State,
    preq: [u8; 7],
    pres: [u8; 7],
    mconfirm: [u8; 16],
    mrand: [u8; 16],
    srand: [u8; 16],
    /// Who the initiator is (its address type and address) and who this device is.
    pub ia: (u8, [u8; 6]),
    pub ra: (u8, [u8; 6]),
    /// The keys this side hands out after encryption (3.6.1).
    resp_keys: u8,
}

/// What an SMP PDU led to.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Send(Vec<u8>),
    /// Pairing failed: the PDU to send and why (for the log).
    Failed(Vec<u8>, &'static str),
    Nothing,
}

impl Responder {
    pub fn new(ia: (u8, [u8; 6]), ra: (u8, [u8; 6]), srand: [u8; 16]) -> Responder {
        Responder { state: State::Idle, preq: [0; 7], pres: [0; 7], mconfirm: [0; 16], mrand: [0; 16], srand, ia, ra, resp_keys: 0 }
    }

    pub fn pairing(&self) -> bool {
        self.state != State::Idle
    }

    fn fail(&mut self, reason: u8, why: &'static str) -> Step {
        self.state = State::Idle;
        Step::Failed(vec![PAIRING_FAILED, reason], why)
    }

    /// One SMP PDU from the host (the initiator).
    pub fn pdu(&mut self, p: &[u8]) -> Step {
        let Some(&code) = p.first() else { return Step::Nothing };
        match code {
            PAIRING_REQUEST => {
                if p.len() != 7 {
                    return self.fail(UNSPECIFIED, "a Pairing Request of the wrong length");
                }
                self.preq.copy_from_slice(p);
                // keys: the initiator gives none, this side its LTK if asked for (EncKey, bit 0)
                self.resp_keys = p[6] & 0x01;
                self.pres = [PAIRING_RESPONSE, IO_NO_INPUT_OUTPUT, 0, AUTH_BONDING, 16, 0, self.resp_keys];
                self.state = State::WaitConfirm;
                Step::Send(self.pres.to_vec())
            }
            PAIRING_CONFIRM if self.state == State::WaitConfirm && p.len() == 17 => {
                self.mconfirm.copy_from_slice(&p[1..]);
                self.state = State::WaitRandom;
                let c = c1(&[0; 16], &self.srand, &self.preq, &self.pres, self.ia.0, &self.ia.1, self.ra.0, &self.ra.1);
                let mut v = vec![PAIRING_CONFIRM];
                v.extend_from_slice(&c);
                Step::Send(v)
            }
            PAIRING_RANDOM if self.state == State::WaitRandom && p.len() == 17 => {
                self.mrand.copy_from_slice(&p[1..]);
                let want = c1(&[0; 16], &self.mrand, &self.preq, &self.pres, self.ia.0, &self.ia.1, self.ra.0, &self.ra.1);
                if want != self.mconfirm {
                    return self.fail(CONFIRM_VALUE_FAILED, "the host's confirm value does not match its random (c1)");
                }
                self.state = State::WaitEncrypt;
                let mut v = vec![PAIRING_RANDOM];
                v.extend_from_slice(&self.srand);
                Step::Send(v)
            }
            PAIRING_FAILED => {
                self.state = State::Idle;
                Step::Nothing
            }
            // keys the initiator hands out (none were asked for) or a PDU out of turn
            ENCRYPTION_INFORMATION..=0x0a => Step::Nothing,
            _ => self.fail(UNSPECIFIED, "an SMP PDU out of turn"),
        }
    }

    /// The STK both sides should now hold (s1 with TK 0, Srand, Mrand), while pairing.
    pub fn stk(&self) -> Option<[u8; 16]> {
        (self.state == State::WaitEncrypt).then(|| s1(&[0; 16], &self.srand, &self.mrand))
    }

    /// The link is encrypted with the STK: the keys this side hands out, and pairing is over.
    pub fn encrypted(&mut self, ltk: Ltk) -> Vec<Vec<u8>> {
        if self.state != State::WaitEncrypt {
            return Vec::new();
        }
        self.state = State::Idle;
        if self.resp_keys & 1 == 0 {
            return Vec::new();
        }
        let mut info = vec![ENCRYPTION_INFORMATION];
        info.extend_from_slice(&ltk.ltk);
        let mut id = vec![MASTER_IDENTIFICATION];
        id.extend_from_slice(&ltk.ediv.to_le_bytes());
        id.extend_from_slice(&ltk.rand);
        vec![info, id]
    }

    pub fn gives_ltk(&self) -> bool {
        self.resp_keys & 1 != 0
    }
}
