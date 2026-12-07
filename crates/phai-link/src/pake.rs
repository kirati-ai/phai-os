//! CPace (draft-irtf-cfrg-cpace, its X25519 and SHA-512 suite): two machines that both know a
//! 6-digit PIN get a strong shared key, and someone in the middle learns nothing to test PINs
//! against offline: each try of theirs is one guess, made on line, which the Server counts
//! (docs/link.md). The key becomes Noise_XXpsk3's pre-shared key.

use phai_crypto::elligator::map_to_curve25519;
use phai_crypto::sha512::Sha512;
use phai_crypto::x25519::x25519;

/// CPace's domain separation for X25519 (the draft's G.DSI).
const DSI: &[u8] = b"CPace255";
/// SHA-512's input block, which the generator string is padded to (the draft's s_in_bytes).
const S_IN_BYTES: usize = 128;

/// A length as LEB128, then the bytes (the draft's prepend_len).
fn lv(x: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut n = x.len();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
    out.extend_from_slice(x);
    out
}

/// The generator from the PIN (`prs`), the channel (`ci`) and the session id (`sid`): the
/// draft's calculate_generator, hashed and mapped with Elligator 2.
fn generator(prs: &[u8], ci: &[u8], sid: &[u8]) -> [u8; 32] {
    let pad = S_IN_BYTES.saturating_sub(1 + lv(prs).len() + lv(DSI).len());
    let s = [lv(DSI), lv(prs), lv(&vec![0u8; pad]), lv(ci), lv(sid)].concat();
    let h = Sha512::digest(&s);
    map_to_curve25519(&h[..32].try_into().unwrap())
}

/// Why the exchange failed.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The other side's share was a low-order point: the shared value came out as zero.
    BadShare,
}

/// One side of CPace, after its share is sent.
pub struct Pake {
    y: [u8; 32],
    share: [u8; 32],
    sid: Vec<u8>,
    initiator: bool,
}

impl Pake {
    /// Starts with the PIN, the channel (the Server's name, so a PIN for one office is no use at
    /// another) and the session id (16 random bytes the initiator chose and sent); `y` is a
    /// random scalar. Returns the share to send.
    pub fn start(pin: &str, ci: &[u8], sid: &[u8], initiator: bool, y: [u8; 32]) -> (Pake, [u8; 32]) {
        let g = generator(pin.as_bytes(), ci, sid);
        let share = x25519(&y, &g);
        (Pake { y, share, sid: sid.to_vec(), initiator }, share)
    }

    /// The other side's share taken: the shared key (the draft's ISK, cut to 32 bytes).
    pub fn finish(self, theirs: &[u8; 32]) -> Result<[u8; 32], Error> {
        let k = x25519(&self.y, theirs);
        if k == [0u8; 32] {
            return Err(Error::BadShare);
        }
        let (ya, yb) = if self.initiator { (self.share, *theirs) } else { (*theirs, self.share) };
        // ISK = H(lv(DSI || "_ISK") || lv(sid) || lv(K) || lv(Ya) || lv(ADa) || lv(Yb) || lv(ADb)),
        // the initiator's share first; no associated data
        let mut h = Sha512::new();
        h.update(&lv(&[DSI, b"_ISK"].concat()));
        h.update(&lv(&self.sid));
        h.update(&lv(&k));
        h.update(&lv(&ya));
        h.update(&lv(&[]));
        h.update(&lv(&yb));
        h.update(&lv(&[]));
        Ok(h.finish()[..32].try_into().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::{Handshake, Keys, Pattern};

    fn rng(b: &mut [u8]) {
        use std::sync::atomic::{AtomicU8, Ordering};
        static N: AtomicU8 = AtomicU8::new(5);
        for x in b {
            *x = N.fetch_add(13, Ordering::Relaxed);
        }
    }

    fn exchange(pin_a: &str, pin_b: &str) -> ([u8; 32], [u8; 32]) {
        let sid = [7u8; 16];
        let (a, ya) = Pake::start(pin_a, b"PHAI-SERVER", &sid, true, [0x11; 32]);
        let (b, yb) = Pake::start(pin_b, b"PHAI-SERVER", &sid, false, [0x22; 32]);
        (a.finish(&yb).unwrap(), b.finish(&ya).unwrap())
    }

    #[test]
    fn the_same_pin_gives_the_same_key() {
        let (a, b) = exchange("482913", "482913");
        assert_eq!(a, b);
        let (c, d) = exchange("482913", "482914");
        assert_ne!(c, d, "one digit off: different keys");
        // another office's name or session: another generator, another key
        assert_ne!(generator(b"482913", b"PHAI-SERVER", &[7; 16]), generator(b"482913", b"OTHER", &[7; 16]));
        assert_ne!(generator(b"482913", b"PHAI-SERVER", &[7; 16]), generator(b"482913", b"PHAI-SERVER", &[8; 16]));
    }

    #[test]
    fn lengths_as_leb128() {
        assert_eq!(lv(b"ab"), vec![2, b'a', b'b']);
        assert_eq!(lv(&[0; 200])[..2], [0xc8, 0x01]);
    }

    #[test]
    fn a_low_order_share_is_refused() {
        let (a, _) = Pake::start("482913", b"S", &[1; 16], true, [0x11; 32]);
        assert_eq!(a.finish(&[0; 32]), Err(Error::BadShare));
        let (a, _) = Pake::start("482913", b"S", &[1; 16], true, [0x11; 32]);
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(a.finish(&one), Err(Error::BadShare), "u = 1 has order 4");
    }

    #[test]
    fn joining_with_the_pin_end_to_end() {
        // CPace's key as Noise_XXpsk3's: the right PIN joins, a wrong one fails at the third message
        for (pin_desktop, ok) in [("482913", true), ("482910", false)] {
            let (a, b) = exchange(pin_desktop, "482913");
            let mut d = Handshake::new(Pattern::XXpsk3, true, b"phai-link 1", Keys::from_private([1; 32]), Some(a), rng);
            let mut s = Handshake::new(Pattern::XXpsk3, false, b"phai-link 1", Keys::from_private([2; 32]), Some(b), rng);
            s.read(&d.write(b"").unwrap()).unwrap();
            d.read(&s.write(b"").unwrap()).unwrap();
            assert_eq!(s.read(&d.write(b"").unwrap()).is_ok(), ok, "PIN {pin_desktop}");
        }
    }
}
