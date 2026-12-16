use super::*;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn cfb128_is_sp800_38a() {
    // NIST SP 800-38A F.3.13 (CFB128-AES128.Encrypt), two blocks, and back (F.3.14)
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
    let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
    let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
    let mut d = plain.clone();
    kdf::cfb(&key, &iv, &mut d, true);
    assert_eq!(d, hex("3b3fd92eb72dad20333449f8e83cfb4ac8a64537a0b3a93fcde3cdad9f1ce58b"));
    kdf::cfb(&key, &iv, &mut d, false);
    assert_eq!(d, plain);
    // a short last block, as a 33-byte secret is
    let mut s = plain[..21].to_vec();
    kdf::cfb(&key, &iv, &mut s, true);
    assert_eq!(s, hex("3b3fd92eb72dad20333449f8e83cfb4ac8a64537a0")[..21]);
}

#[test]
fn derivations_give_what_is_asked() {
    let a = kdf::kdfa(b"key", "ATH", b"u", b"v", 32);
    assert_eq!(a.len(), 32);
    assert_ne!(a, kdf::kdfa(b"key", "CFB", b"u", b"v", 32), "the label counts");
    assert_ne!(a, kdf::kdfa(b"key", "ATH", b"v", b"u", 32), "the order of the nonces counts");
    // the length is in the input (SP 800-108), so a shorter output is not a prefix of a longer one
    assert_ne!(kdf::kdfa(b"key", "ATH", b"u", b"v", 16)[..], a[..16]);
    assert_eq!(kdf::kdfa(b"k", "CFB", b"", b"", 70).len(), 70);
    let e = kdf::kdfe(b"z", "SECRET", b"u", b"v", 32);
    assert_eq!(e[..], Sha256::digest(&[&1u32.to_be_bytes()[..], b"z", b"SECRET\0", b"u", b"v"].concat())[..]);
}

#[test]
fn a_pcr_selection() {
    assert_eq!(pcr_selection(&[7]).unwrap(), hex("00000001000b03800000"));
    assert_eq!(pcr_selection(&[0, 9, 23]).unwrap(), hex("00000001000b03010280"));
    assert!(pcr_selection(&[24]).is_err());
    assert_eq!(sorted(&[9, 7, 9]), vec![7, 9]);
    // PolicyPCR's digest moves with every value and with the selection
    let z = [[0u8; 32]];
    assert_ne!(policy_pcr(&[7], &z).unwrap(), policy_pcr(&[8], &z).unwrap());
    assert_ne!(policy_pcr(&[7], &z).unwrap(), policy_pcr(&[7], &[[1u8; 32]]).unwrap());
}

/// A TPM that answers with what it is given, and keeps what it was asked.
struct Fake {
    answers: Vec<Vec<u8>>,
    asked: Vec<Vec<u8>>,
}

impl Transport for &mut Fake {
    fn transmit(&mut self, command: &[u8]) -> Result<Vec<u8>> {
        self.asked.push(command.to_vec());
        if self.answers.is_empty() {
            return Err(Error::Io("no more".into()));
        }
        Ok(self.answers.remove(0))
    }
}

fn answer(tag: u16, rc: u32, body: &[u8]) -> Vec<u8> {
    let mut w = W::default();
    w.u16(tag).u32(10 + body.len() as u32).u32(rc).raw(body);
    w.0
}

#[test]
fn pcr_read_asked_and_read() {
    let mut body = W::default();
    body.u32(42).raw(&pcr_selection(&[7, 9]).unwrap()).u32(2).b(&[7u8; 32]).b(&[9u8; 32]);
    let mut f = Fake { answers: vec![answer(ST_NO_SESSIONS, 0, &body.0)], asked: vec![] };
    let v = Tpm::new(&mut f).pcr_read(&[9, 7]).unwrap();
    assert_eq!(v, vec![[7u8; 32], [9u8; 32]]);
    // TPM2_PCR_Read, no sessions: tag, size 20, its code, the selection
    assert_eq!(f.asked[0], hex("8001000000140000017e00000001000b03800200"));
    // a TPM with no SHA-256 bank answers with an empty selection
    let mut body = W::default();
    body.u32(1).u32(1).u16(ALG_SHA256).u8(3).raw(&[0, 0, 0]).u32(0);
    let mut f = Fake { answers: vec![answer(ST_NO_SESSIONS, 0, &body.0)], asked: vec![] };
    assert_eq!(Tpm::new(&mut f).pcr_read(&[7]), Err(Error::NoSha256Bank));
    // a refusal is the TPM's code, with words for the policy failure
    let mut f = Fake { answers: vec![answer(ST_NO_SESSIONS, 0x99D, &[])], asked: vec![] };
    assert_eq!(Tpm::new(&mut f).pcr_read(&[7]), Err(Error::Rc(0x99D)));
    assert!(Error::Rc(0x99D).to_string().contains("PCRs"));
}

#[test]
fn broken_answers_are_errors_not_panics() {
    // every cut of a good answer, and bytes changed through it: an error or a value, never a panic
    let mut body = W::default();
    body.u32(42).raw(&pcr_selection(&[7]).unwrap()).u32(1).b(&[7u8; 32]);
    let good = answer(ST_NO_SESSIONS, 0, &body.0);
    let mut seed = 0x1234_5678u32;
    for cut in 0..good.len() {
        let mut f = Fake { answers: vec![good[..cut].to_vec()], asked: vec![] };
        assert!(Tpm::new(&mut f).pcr_read(&[7]).is_err());
    }
    for _ in 0..3000 {
        let mut a = good.clone();
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let at = (seed >> 8) as usize % a.len();
        a[at] = (seed >> 20) as u8;
        let mut f = Fake { answers: vec![a.clone(), a.clone(), a], asked: vec![] };
        let mut t = Tpm::new(&mut f);
        let _ = t.pcr_read(&[7]);
        let mut f2 = Fake { answers: vec![good.clone()], asked: vec![] };
        let _ = Tpm::new(&mut f2).create_srk();
    }
    // a storage key's public area cut anywhere
    let t = srk_template();
    for cut in 0..t.len() {
        assert!(ecc_point(&t[..cut]).is_err());
    }
    assert_eq!(ecc_point(&t).unwrap(), ([0u8; 32], [0u8; 32]));
}

#[test]
fn the_templates() {
    // TPMA_OBJECT of the storage key: fixedTPM, fixedParent, sensitiveDataOrigin, userWithAuth,
    // noDA, restricted, decrypt (0x00030472, as the TCG's SRK template)
    let t = srk_template();
    assert_eq!(&t[..8], &hex("0023000b00030472")[..]);
    assert_eq!(t.len(), 2 + 2 + 4 + 2 + 6 + 2 + 2 + 2 + 34 + 34);
    // the sealed object: no userWithAuth, so only its PCR policy opens it
    let s = sealed_template(&[5u8; 32]);
    assert_eq!(&s[..8], &hex("0008000b00000412")[..]);
    assert_eq!(object_name(&s)[..2], [0, 0x0b]);
}
