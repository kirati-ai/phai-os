//! The Noise Protocol Framework, revision 34 (noiseprotocol.org/noise.html), with the one
//! suite Phai uses: 25519, ChaChaPoly, SHA256 (blueprint: Noise XX). Sections 5.1-5.3 (the
//! cipher, symmetric and handshake states), 7.5 (XX) and 9 (pre-shared keys: XXpsk3, where the
//! key comes from the PIN's PAKE, docs/link.md).

use phai_crypto::chacha;
use phai_crypto::mac::hmac_sha256;
use phai_crypto::x25519;
use phai_crypto::Sha256;

/// The largest Noise message (section 3).
pub const MAX_MESSAGE: usize = 65535;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// A message that does not decrypt: changed on the way, the wrong key, or out of order.
    Decrypt,
    /// Shorter than its pattern needs.
    Short,
    /// Longer than 65535 bytes.
    TooLong,
    /// A Diffie-Hellman result of all zeros: the other side sent a low-order point.
    BadKey,
    /// write when it is the other side's turn, or after the end.
    Turn,
    /// The nonce ran out (2^64 - 1 messages): never in practice, refused all the same.
    Exhausted,
}

/// Noise's HKDF (section 4.3): two or three outputs from HMAC-SHA256.
fn hkdf(ck: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let temp = hmac_sha256(ck, ikm);
    let o1 = hmac_sha256(&temp, &[1]);
    let o2 = hmac_sha256(&temp, &[&o1[..], &[2]].concat());
    let o3 = hmac_sha256(&temp, &[&o2[..], &[3]].concat());
    (o1, o2, o3)
}

fn nonce(n: u64) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_le_bytes());
    b
}

/// CipherState (section 5.1): a key and a counter.
#[derive(Clone)]
pub struct CipherState {
    k: Option<[u8; 32]>,
    n: u64,
}

impl CipherState {
    fn new() -> CipherState {
        CipherState { k: None, n: 0 }
    }

    fn with(k: [u8; 32]) -> CipherState {
        CipherState { k: Some(k), n: 0 }
    }

    pub fn encrypt(&mut self, ad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
        let Some(k) = self.k else { return Ok(plain.to_vec()) };
        if self.n == u64::MAX {
            return Err(Error::Exhausted);
        }
        let c = chacha::seal(&k, &nonce(self.n), ad, plain);
        self.n += 1;
        Ok(c)
    }

    /// A message decrypted; on failure the counter does not move, so a forged message cannot
    /// knock the two sides out of step.
    pub fn decrypt(&mut self, ad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let Some(k) = self.k else { return Ok(sealed.to_vec()) };
        if self.n == u64::MAX {
            return Err(Error::Exhausted);
        }
        let p = chacha::open(&k, &nonce(self.n), ad, sealed).ok_or(Error::Decrypt)?;
        self.n += 1;
        Ok(p)
    }
}

/// SymmetricState (section 5.2).
#[derive(Clone)]
struct Symmetric {
    ck: [u8; 32],
    h: [u8; 32],
    c: CipherState,
}

impl Symmetric {
    fn new(name: &[u8]) -> Symmetric {
        let mut h = [0u8; 32];
        if name.len() <= 32 {
            h[..name.len()].copy_from_slice(name);
        } else {
            h = Sha256::digest(name);
        }
        Symmetric { ck: h, h, c: CipherState::new() }
    }

    fn mix_key(&mut self, ikm: &[u8]) {
        let (ck, k, _) = hkdf(&self.ck, ikm);
        self.ck = ck;
        self.c = CipherState::with(k);
    }

    fn mix_hash(&mut self, data: &[u8]) {
        self.h = Sha256::digest(&[&self.h[..], data].concat());
    }

    fn mix_key_and_hash(&mut self, ikm: &[u8]) {
        let (ck, th, k) = hkdf(&self.ck, ikm);
        self.ck = ck;
        self.mix_hash(&th);
        self.c = CipherState::with(k);
    }

    fn encrypt_and_hash(&mut self, plain: &[u8]) -> Result<Vec<u8>, Error> {
        let h = self.h;
        let c = self.c.encrypt(&h, plain)?;
        self.mix_hash(&c);
        Ok(c)
    }

    fn decrypt_and_hash(&mut self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let h = self.h;
        let p = self.c.decrypt(&h, sealed)?;
        self.mix_hash(sealed);
        Ok(p)
    }

    fn split(&self) -> (CipherState, CipherState) {
        let (k1, k2, _) = hkdf(&self.ck, &[]);
        (CipherState::with(k1), CipherState::with(k2))
    }
}

/// The handshake's tokens (section 7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    E,
    S,
    Ee,
    Es,
    Se,
    Psk,
}

/// The handshakes Phai uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// Both sides send their static keys, encrypted (7.5): machines that already know each other
    /// check the key they get against the one they kept.
    XX,
    /// XX with a pre-shared key mixed in at the end (9.4): joining with the PIN, the key from
    /// the PIN's PAKE.
    XXpsk3,
}

impl Pattern {
    fn name(self) -> &'static [u8] {
        match self {
            Pattern::XX => b"Noise_XX_25519_ChaChaPoly_SHA256",
            Pattern::XXpsk3 => b"Noise_XXpsk3_25519_ChaChaPoly_SHA256",
        }
    }

    fn messages(self) -> Vec<Vec<Token>> {
        use Token::*;
        let mut m = vec![vec![E], vec![E, Ee, S, Es], vec![S, Se]];
        if self == Pattern::XXpsk3 {
            m[2].push(Psk);
        }
        m
    }
}

/// Random bytes, from the operating system (a fixed source in tests).
pub type Rng = fn(&mut [u8]);

/// A key pair on Curve25519.
#[derive(Clone)]
pub struct Keys {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

impl Keys {
    pub fn from_private(private: [u8; 32]) -> Keys {
        Keys { private, public: x25519::public(&private) }
    }

    pub fn generate(rng: Rng) -> Keys {
        let mut p = [0u8; 32];
        rng(&mut p);
        Keys::from_private(p)
    }
}

fn dh(k: &Keys, public: &[u8; 32]) -> Result<[u8; 32], Error> {
    let r = x25519::x25519(&k.private, public);
    if r == [0u8; 32] {
        return Err(Error::BadKey);
    }
    Ok(r)
}

/// HandshakeState (section 5.3).
pub struct Handshake {
    sym: Symmetric,
    s: Keys,
    e: Option<Keys>,
    rs: Option<[u8; 32]>,
    re: Option<[u8; 32]>,
    initiator: bool,
    psk: Option<[u8; 32]>,
    pattern: Pattern,
    messages: Vec<Vec<Token>>,
    next: usize,
    rng: Rng,
}

impl Handshake {
    /// A handshake for `pattern`, as the initiator or the responder, with this machine's static
    /// keys, a prologue both sides must agree on (Phai puts its version there), and for XXpsk3
    /// the pre-shared key.
    pub fn new(pattern: Pattern, initiator: bool, prologue: &[u8], s: Keys, psk: Option<[u8; 32]>, rng: Rng) -> Handshake {
        let mut sym = Symmetric::new(pattern.name());
        sym.mix_hash(prologue);
        Handshake { sym, s, e: None, rs: None, re: None, initiator, psk, pattern, messages: pattern.messages(), next: 0, rng }
    }

    fn my_turn(&self) -> bool {
        (self.next % 2 == 0) == self.initiator
    }

    pub fn finished(&self) -> bool {
        self.next == self.messages.len()
    }

    /// The other side's static key, once it has been sent.
    pub fn remote_static(&self) -> Option<[u8; 32]> {
        self.rs
    }

    /// The handshake hash (section 5.2, GetHandshakeHash): the same on both sides when nothing
    /// was changed on the way; it binds anything later to this handshake.
    pub fn hash(&self) -> [u8; 32] {
        self.sym.h
    }

    fn dh_token(&self, t: Token) -> Result<[u8; 32], Error> {
        let e = self.e.as_ref().ok_or(Error::Turn)?;
        let (re, rs) = (self.re.ok_or(Error::Turn), self.rs.ok_or(Error::Turn));
        match (t, self.initiator) {
            (Token::Ee, _) => dh(e, &re?),
            (Token::Es, true) | (Token::Se, false) => dh(e, &rs?),
            (Token::Es, false) | (Token::Se, true) => dh(&self.s, &re?),
            _ => Err(Error::Turn),
        }
    }

    /// The next handshake message, carrying `payload`.
    pub fn write(&mut self, payload: &[u8]) -> Result<Vec<u8>, Error> {
        if self.finished() || !self.my_turn() {
            return Err(Error::Turn);
        }
        // refused before anything changes: the most a handshake message adds is 96 bytes
        if payload.len() + 96 > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        let mut out = Vec::new();
        let psk_mode = self.pattern == Pattern::XXpsk3;
        for t in self.messages[self.next].clone() {
            match t {
                Token::E => {
                    let e = Keys::generate(self.rng);
                    out.extend_from_slice(&e.public);
                    self.sym.mix_hash(&e.public);
                    if psk_mode {
                        self.sym.mix_key(&e.public);
                    }
                    self.e = Some(e);
                }
                Token::S => {
                    let pk = self.s.public;
                    out.extend(self.sym.encrypt_and_hash(&pk)?);
                }
                Token::Psk => {
                    let psk = self.psk.ok_or(Error::Turn)?;
                    self.sym.mix_key_and_hash(&psk);
                }
                dh_t => {
                    let k = self.dh_token(dh_t)?;
                    self.sym.mix_key(&k);
                }
            }
        }
        out.extend(self.sym.encrypt_and_hash(payload)?);
        if out.len() > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        self.next += 1;
        Ok(out)
    }

    /// The other side's next handshake message read: its payload.
    pub fn read(&mut self, msg: &[u8]) -> Result<Vec<u8>, Error> {
        if self.finished() || self.my_turn() {
            return Err(Error::Turn);
        }
        if msg.len() > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        // a failed message leaves the handshake as it was: the state is changed on a copy
        let mut sym = self.sym.clone();
        let (mut re, mut rs) = (self.re, self.rs);
        let mut rest = msg;
        let psk_mode = self.pattern == Pattern::XXpsk3;
        for t in self.messages[self.next].clone() {
            match t {
                Token::E => {
                    let k: [u8; 32] = rest.get(..32).ok_or(Error::Short)?.try_into().unwrap();
                    rest = &rest[32..];
                    sym.mix_hash(&k);
                    if psk_mode {
                        sym.mix_key(&k);
                    }
                    re = Some(k);
                }
                Token::S => {
                    let n = if sym.c.k.is_some() { 48 } else { 32 };
                    let sealed = rest.get(..n).ok_or(Error::Short)?;
                    rest = &rest[n..];
                    rs = Some(sym.decrypt_and_hash(sealed)?.try_into().map_err(|_| Error::Short)?);
                }
                Token::Psk => {
                    let psk = self.psk.ok_or(Error::Turn)?;
                    sym.mix_key_and_hash(&psk);
                }
                dh_t => {
                    let (sre, srs) = (self.re, self.rs);
                    self.re = re;
                    self.rs = rs;
                    let k = self.dh_token(dh_t);
                    self.re = sre;
                    self.rs = srs;
                    sym.mix_key(&k?);
                }
            }
        }
        let payload = sym.decrypt_and_hash(rest)?;
        self.sym = sym;
        self.re = re;
        self.rs = rs;
        self.next += 1;
        Ok(payload)
    }

    /// After the last message: the two directions' ciphers (section 5.2, Split).
    pub fn split(self) -> Result<Transport, Error> {
        if !self.finished() {
            return Err(Error::Turn);
        }
        let (c1, c2) = self.sym.split();
        let (send, recv) = if self.initiator { (c1, c2) } else { (c2, c1) };
        Ok(Transport { send, recv, hash: self.sym.h, remote: self.rs })
    }
}

/// The channel after the handshake: each direction its own key and counter.
pub struct Transport {
    send: CipherState,
    recv: CipherState,
    pub hash: [u8; 32],
    pub remote: Option<[u8; 32]>,
}

impl Transport {
    pub fn send(&mut self, plain: &[u8]) -> Result<Vec<u8>, Error> {
        if plain.len() + 16 > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        self.send.encrypt(&[], plain)
    }

    pub fn recv(&mut self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.recv.decrypt(&[], sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};

    fn rng(b: &mut [u8]) {
        static N: AtomicU8 = AtomicU8::new(3);
        for x in b {
            *x = N.fetch_add(11, Ordering::Relaxed);
        }
    }

    fn pair(p: Pattern, psk_i: Option<[u8; 32]>, psk_r: Option<[u8; 32]>) -> (Handshake, Handshake) {
        let i = Handshake::new(p, true, b"phai-link 1", Keys::from_private([1; 32]), psk_i, rng);
        let r = Handshake::new(p, false, b"phai-link 1", Keys::from_private([2; 32]), psk_r, rng);
        (i, r)
    }

    #[test]
    fn xx_both_ways() {
        let (mut i, mut r) = pair(Pattern::XX, None, None);
        let m1 = i.write(b"").unwrap();
        assert_eq!(m1.len(), 32, "-> e");
        r.read(&m1).unwrap();
        let m2 = r.write(b"hello").unwrap();
        assert_eq!(m2.len(), 32 + 48 + 5 + 16, "<- e, ee, s, es with an encrypted payload");
        assert_eq!(i.read(&m2).unwrap(), b"hello");
        let m3 = i.write(b"").unwrap();
        assert_eq!(m3.len(), 48 + 16, "-> s, se");
        r.read(&m3).unwrap();
        assert!(i.finished() && r.finished());
        assert_eq!(i.hash(), r.hash());
        assert_eq!(i.remote_static(), Some(Keys::from_private([2; 32]).public));
        assert_eq!(r.remote_static(), Some(Keys::from_private([1; 32]).public));
        let (mut ti, mut tr) = (i.split().unwrap(), r.split().unwrap());
        let c = ti.send("สวัสดี".as_bytes()).unwrap();
        assert_eq!(tr.recv(&c).unwrap(), "สวัสดี".as_bytes());
        let c2 = tr.send(b"back").unwrap();
        assert_eq!(ti.recv(&c2).unwrap(), b"back");
        // a replay or a message out of order does not decrypt, and does not knock the counter
        assert_eq!(tr.recv(&c), Err(Error::Decrypt));
        let a = ti.send(b"a").unwrap();
        let b = ti.send(b"b").unwrap();
        assert_eq!(tr.recv(&b), Err(Error::Decrypt));
        assert_eq!(tr.recv(&a).unwrap(), b"a");
        assert_eq!(tr.recv(&b).unwrap(), b"b");
    }

    #[test]
    fn the_names_and_the_hkdf() {
        // a name over 32 bytes is hashed, one of 32 or fewer padded (section 5.2)
        assert_eq!(Pattern::XX.name().len(), 32);
        let s = Symmetric::new(Pattern::XX.name());
        assert_eq!(&s.h[..], Pattern::XX.name());
        let s = Symmetric::new(Pattern::XXpsk3.name());
        assert_eq!(s.h, Sha256::digest(Pattern::XXpsk3.name()));
        // HKDF's outputs chain: out2 = HMAC(temp, out1 || 2)
        let (a, b, c) = hkdf(&[7; 32], b"ikm");
        let t = hmac_sha256(&[7; 32], b"ikm");
        assert_eq!(a, hmac_sha256(&t, &[1]));
        assert_eq!(b, hmac_sha256(&t, &[&a[..], &[2]].concat()));
        assert_eq!(c, hmac_sha256(&t, &[&b[..], &[3]].concat()));
    }

    #[test]
    fn psk_must_match() {
        let (mut i, mut r) = pair(Pattern::XXpsk3, Some([9; 32]), Some([9; 32]));
        r.read(&i.write(b"").unwrap()).unwrap();
        i.read(&r.write(b"").unwrap()).unwrap();
        r.read(&i.write(b"").unwrap()).unwrap();
        assert_eq!(i.hash(), r.hash());
        // another key: the third message does not decrypt, and the responder's state is unchanged
        let (mut i, mut r) = pair(Pattern::XXpsk3, Some([9; 32]), Some([8; 32]));
        r.read(&i.write(b"").unwrap()).unwrap();
        i.read(&r.write(b"").unwrap()).unwrap();
        let m3 = i.write(b"").unwrap();
        assert_eq!(r.read(&m3), Err(Error::Decrypt));
        assert!(!r.finished());
    }

    #[test]
    fn what_is_refused() {
        // a changed byte anywhere in a message
        let (mut i, mut r) = pair(Pattern::XX, None, None);
        r.read(&i.write(b"").unwrap()).unwrap();
        let mut m2 = r.write(b"x").unwrap();
        m2[40] ^= 1;
        assert_eq!(i.read(&m2), Err(Error::Decrypt));
        // another prologue: the handshake fails at the first encrypted part
        let mut i = Handshake::new(Pattern::XX, true, b"phai-link 1", Keys::from_private([1; 32]), None, rng);
        let mut r = Handshake::new(Pattern::XX, false, b"phai-link 2", Keys::from_private([2; 32]), None, rng);
        r.read(&i.write(b"").unwrap()).unwrap();
        assert_eq!(i.read(&r.write(b"").unwrap()), Err(Error::Decrypt));
        // a low-order point as the ephemeral key (all zeros): refused, not a zero key
        let (_, mut r) = pair(Pattern::XX, None, None);
        r.read(&[0u8; 32]).unwrap();
        assert_eq!(r.write(b""), Err(Error::BadKey));
        // out of turn, cut short, too long
        let (mut i, mut r) = pair(Pattern::XX, None, None);
        assert_eq!(r.write(b""), Err(Error::Turn));
        assert_eq!(r.read(&[1; 31]), Err(Error::Short));
        assert_eq!(i.read(&[0; 10]), Err(Error::Turn));
        assert_eq!(i.write(&vec![0; MAX_MESSAGE]), Err(Error::TooLong));
    }
}
