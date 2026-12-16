//! Phai's TPM 2.0 (docs/disk-encryption.md ข6), written from the TCG TPM 2.0 Library
//! specification (Part 1 Architecture, Part 2 Structures, Part 3 Commands), no tpm2-tss.
//!
//! What it is for: a disk's key sealed to the machine's boot (`seal`), given back only by the same
//! TPM while the PCRs that recorded the boot hold the same values (`unseal`). Every secret that
//! crosses the bus to the chip is encrypted: each command that carries one runs in a session
//! salted by ECDH with the TPM's own storage key (Part 1 19.6.13, 11.4.10.3), and its secret
//! parameter is encrypted with AES-128 in CFB mode (Part 1 21.3), its command and response proved
//! by HMAC-SHA256 (Part 1 19.6.5, 19.6.12). The storage key is made again each time from the
//! owner's seed with the TCG's template, and its name is kept beside the sealed blob: a chip put
//! between the board and the TPM that answers with a key of its own is refused (`Error::OtherTpm`).
//!
//! What if...
//! - the TPM has no SHA-256 PCR bank, its owner has a password, it is locked out, or it is a
//!   different chip (a new board): `seal` or `unseal` fails with a reason, and the disk is opened
//!   by its password, as on a machine with no TPM;
//! - an answer is short, too long, or claims sizes beyond itself: `Error::Malformed`, never a panic
//!   (every read is checked);
//! - the PCRs changed (a new kernel, another initramfs, another command line, Secure Boot turned
//!   off): the TPM refuses (`Error::Rc` 0x99D, a policy failure), and the password is asked.

pub mod kdf;
#[cfg(target_os = "linux")]
pub mod dev;
#[cfg(test)]
mod tests;

use phai_crypto::Sha256;

/// Part 2 6.9: TPM_ST
pub const ST_NO_SESSIONS: u16 = 0x8001;
pub const ST_SESSIONS: u16 = 0x8002;
/// Part 2 6.5: TPM_CC
pub const CC_CREATE_PRIMARY: u32 = 0x131;
pub const CC_CREATE: u32 = 0x153;
pub const CC_LOAD: u32 = 0x157;
pub const CC_UNSEAL: u32 = 0x15E;
pub const CC_FLUSH_CONTEXT: u32 = 0x165;
pub const CC_START_AUTH_SESSION: u32 = 0x176;
pub const CC_PCR_READ: u32 = 0x17E;
pub const CC_POLICY_PCR: u32 = 0x17F;
pub const CC_PCR_EXTEND: u32 = 0x182;
/// Part 2 7.4, 7.5: handles
pub const RH_OWNER: u32 = 0x4000_0001;
pub const RH_NULL: u32 = 0x4000_0007;
pub const RS_PW: u32 = 0x4000_0009;
/// Part 2 6.3: TPM_ALG_ID
pub const ALG_SHA256: u16 = 0x000B;
pub const ALG_AES: u16 = 0x0006;
pub const ALG_KEYEDHASH: u16 = 0x0008;
pub const ALG_NULL: u16 = 0x0010;
pub const ALG_ECC: u16 = 0x0023;
pub const ALG_CFB: u16 = 0x0043;
/// Part 2 6.4: TPM_ECC_NIST_P256
pub const ECC_NIST_P256: u16 = 0x0003;
/// Part 2 6.11: TPM_SE
pub const SE_HMAC: u8 = 0x00;
pub const SE_POLICY: u8 = 0x01;
/// Part 2 8.4: TPMA_SESSION
pub const CONTINUE_SESSION: u8 = 0x01;
pub const DECRYPT: u8 = 0x20;
pub const ENCRYPT: u8 = 0x40;
/// Part 2 8.3: TPMA_OBJECT
pub const FIXED_TPM: u32 = 1 << 1;
pub const FIXED_PARENT: u32 = 1 << 4;
pub const SENSITIVE_DATA_ORIGIN: u32 = 1 << 5;
pub const USER_WITH_AUTH: u32 = 1 << 6;
pub const NO_DA: u32 = 1 << 10;
pub const RESTRICTED: u32 = 1 << 16;
pub const DECRYPT_KEY: u32 = 1 << 17;

/// A command or answer larger than this is refused (TPM2_PT_MAX_COMMAND_SIZE is 4096 on every TPM
/// known; the bound keeps a broken answer from asking for gigabytes).
pub const MAX_MESSAGE: usize = 8192;
/// The most a sealed secret may be (TPM2B_SENSITIVE_DATA: 128 bytes, Part 2 11.1.14).
pub const MAX_SEALED: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The TPM answered with this response code (Part 2 6.6).
    Rc(u32),
    /// An answer that does not parse.
    Malformed(&'static str),
    /// A response HMAC that does not check: the answer did not come from the session's TPM.
    BadHmac,
    /// The storage key the TPM made is not the one the secret was sealed under: another TPM, a
    /// cleared one, or something answering in its place.
    OtherTpm,
    /// No SHA-256 bank for the PCRs asked.
    NoSha256Bank,
    /// The device, or the kernel's random bytes.
    Io(String),
    /// A caller's mistake (a secret too long, a PCR number beyond 23).
    Bad(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Rc(rc) => write!(f, "the TPM refused (response code {rc:#x}{})", rc_words(*rc)),
            Error::Malformed(w) => write!(f, "the TPM's answer does not parse: {w}"),
            Error::BadHmac => write!(f, "the TPM's answer failed its HMAC"),
            Error::OtherTpm => write!(f, "this is not the TPM the key was sealed with"),
            Error::NoSha256Bank => write!(f, "the TPM has no SHA-256 PCR bank"),
            Error::Io(e) => write!(f, "{e}"),
            Error::Bad(w) => write!(f, "{w}"),
        }
    }
}

/// Words for the response codes people meet (Part 2 6.6): the format-1 codes carry the
/// parameter, handle or session number in their high bits, so the low bits are compared.
pub fn rc_words(rc: u32) -> &'static str {
    let fmt1 = rc & 0x80 != 0;
    match if fmt1 { rc & 0xBF } else { rc } {
        0x9D if fmt1 => ": the PCRs are not what the key was sealed to",
        0xA2 if fmt1 => ": wrong authorization",
        0x921 => ": locked out after wrong tries",
        0x101 => ": the TPM failed",
        0x100 => ": the TPM is not started",
        _ => "",
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Something that carries one command to a TPM and its answer back.
pub trait Transport {
    fn transmit(&mut self, command: &[u8]) -> Result<Vec<u8>>;
}

/// Big-endian marshalling (Part 1 9.2: every integer is sent most significant byte first).
#[derive(Default)]
pub struct W(pub Vec<u8>);

impl W {
    pub fn u8(&mut self, v: u8) -> &mut W {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut W {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut W {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn raw(&mut self, b: &[u8]) -> &mut W {
        self.0.extend_from_slice(b);
        self
    }
    /// A TPM2B: a 16-bit size, then the bytes.
    pub fn b(&mut self, b: &[u8]) -> &mut W {
        self.u16(b.len() as u16).raw(b)
    }
}

/// Reading an answer: every read checked against what is left.
pub struct R<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> R<'a> {
    pub fn new(b: &'a [u8]) -> R<'a> {
        R { b, at: 0 }
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len()).ok_or(Error::Malformed("shorter than it says"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn b(&mut self) -> Result<&'a [u8]> {
        let n = self.u16()? as usize;
        self.take(n)
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.b[self.at..];
        self.at = self.b.len();
        s
    }
    pub fn left(&self) -> usize {
        self.b.len() - self.at
    }
}

/// TPML_PCR_SELECTION with one SHA-256 bank (Part 2 10.6.2, 10.9.7): PCRs 0-23.
pub fn pcr_selection(pcrs: &[u32]) -> Result<Vec<u8>> {
    let mut bits = [0u8; 3];
    for &p in pcrs {
        if p > 23 {
            return Err(Error::Bad("a PCR beyond 23"));
        }
        bits[p as usize / 8] |= 1 << (p % 8);
    }
    let mut w = W::default();
    w.u32(1).u16(ALG_SHA256).u8(3).raw(&bits);
    Ok(w.0)
}

/// The PCRs a selection names, in order.
pub fn sorted(pcrs: &[u32]) -> Vec<u32> {
    let mut v: Vec<u32> = pcrs.to_vec();
    v.sort_unstable();
    v.dedup();
    v
}

/// The policy digest TPM2_PolicyPCR leaves in a new session (Part 3 23.7):
/// H(0…0 || TPM_CC_PolicyPCR || pcrs || H(the PCRs' values in order)).
pub fn policy_pcr(pcrs: &[u32], values: &[[u8; 32]]) -> Result<[u8; 32]> {
    let mut d = Sha256::new();
    for v in values {
        d.update(v);
    }
    let pcr_digest = d.finish();
    let mut p = Sha256::new();
    p.update(&[0u8; 32]);
    p.update(&CC_POLICY_PCR.to_be_bytes());
    p.update(&pcr_selection(pcrs)?);
    p.update(&pcr_digest);
    Ok(p.finish())
}

/// The storage key's public template: the TCG's ECC P-256 SRK (TCG TPM v2.0 Provisioning
/// Guidance 7.5.1, the EK Credential Profile's template L-2 with the storage attributes), so the
/// key is the same each time it is made from the owner's seed.
pub fn srk_template() -> Vec<u8> {
    let mut w = W::default();
    w.u16(ALG_ECC).u16(ALG_SHA256);
    w.u32(FIXED_TPM | FIXED_PARENT | SENSITIVE_DATA_ORIGIN | USER_WITH_AUTH | NO_DA | RESTRICTED | DECRYPT_KEY);
    w.b(&[]); // authPolicy
    w.u16(ALG_AES).u16(128).u16(ALG_CFB); // symmetric
    w.u16(ALG_NULL); // scheme
    w.u16(ECC_NIST_P256);
    w.u16(ALG_NULL); // kdf
    w.b(&[0u8; 32]).b(&[0u8; 32]); // unique
    w.0
}

/// A sealed data object's public template (Part 2 12.2.4, keyedhash with a null scheme):
/// usable only through its policy (no userWithAuth), bound to this TPM and this parent.
pub fn sealed_template(policy: &[u8; 32]) -> Vec<u8> {
    let mut w = W::default();
    w.u16(ALG_KEYEDHASH).u16(ALG_SHA256);
    w.u32(FIXED_TPM | FIXED_PARENT | NO_DA);
    w.b(policy);
    w.u16(ALG_NULL); // keyedhash scheme
    w.b(&[]); // unique
    w.0
}

/// An object's name (Part 1 16): its name algorithm, then the hash of its public area.
pub fn object_name(public: &[u8]) -> Vec<u8> {
    let mut n = ALG_SHA256.to_be_bytes().to_vec();
    n.extend_from_slice(&Sha256::digest(public));
    n
}

/// A permanent handle's name is the handle itself (Part 1 16).
pub fn handle_name(h: u32) -> Vec<u8> {
    h.to_be_bytes().to_vec()
}

/// The ECC point of an ECC key's public area (TPMT_PUBLIC, Part 2 12.2.4).
pub fn ecc_point(public: &[u8]) -> Result<([u8; 32], [u8; 32])> {
    let mut r = R::new(public);
    if r.u16()? != ALG_ECC {
        return Err(Error::Malformed("the storage key is not ECC"));
    }
    r.u16()?; // nameAlg
    r.u32()?; // attributes
    r.b()?; // authPolicy
    if r.u16()? != ALG_NULL {
        r.u16()?;
        r.u16()?;
    }
    if r.u16()? != ALG_NULL {
        r.u16()?;
    }
    if r.u16()? != ECC_NIST_P256 {
        return Err(Error::Malformed("the storage key is not on P-256"));
    }
    if r.u16()? != ALG_NULL {
        r.u16()?;
    }
    let x: [u8; 32] = r.b()?.try_into().map_err(|_| Error::Malformed("the storage key's x is not 32 bytes"))?;
    let y: [u8; 32] = r.b()?.try_into().map_err(|_| Error::Malformed("the storage key's y is not 32 bytes"))?;
    Ok((x, y))
}

/// A session the caller holds with the TPM (Part 1 19.6).
pub struct Session {
    pub handle: u32,
    key: Vec<u8>,
    nonce_tpm: Vec<u8>,
    nonce_caller: Vec<u8>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.key.fill(0);
    }
}

/// How a command is authorized.
pub enum Auth<'a> {
    None,
    /// An empty password (the owner's storage key, a PCR).
    Password,
    /// A session, with these attributes (DECRYPT: the first parameter goes encrypted; ENCRYPT:
    /// the first answer comes encrypted).
    Session(&'a mut Session, u8),
}

/// The storage key, made for this sitting.
pub struct Srk {
    pub handle: u32,
    pub name: Vec<u8>,
    pub point: ([u8; 32], [u8; 32]),
}

/// What `seal` gives, to keep beside the disk: the PCRs, the storage key's name, and the sealed
/// object's private (encrypted by the TPM) and public parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub pcrs: Vec<u32>,
    pub srk_name: Vec<u8>,
    pub private: Vec<u8>,
    pub public: Vec<u8>,
}

pub struct Tpm<T: Transport> {
    pub t: T,
}

fn random(n: usize) -> Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    phai_sys::random::fill(&mut v).map_err(|e| Error::Io(format!("random bytes: {e}")))?;
    Ok(v)
}

/// Bytes compared in time that does not depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

impl<T: Transport> Tpm<T> {
    pub fn new(t: T) -> Tpm<T> {
        Tpm { t }
    }

    /// One command: its handles (each with its name, for the HMAC), how it is authorized, and
    /// its parameters. Gives the answer's handles (`out_handles` of them) and its parameters,
    /// decrypted and checked when a session was used.
    pub fn run(&mut self, cc: u32, handles: &[(u32, &[u8])], out_handles: usize, mut params: Vec<u8>, auth: Auth) -> Result<(Vec<u32>, Vec<u8>)> {
        let mut w = W::default();
        w.u16(if matches!(auth, Auth::None) { ST_NO_SESSIONS } else { ST_SESSIONS }).u32(0).u32(cc);
        for (h, _) in handles {
            w.u32(*h);
        }
        let (mut session, session_attrs) = match auth {
            Auth::None => (None, 0u8),
            Auth::Password => {
                w.u32(9).u32(RS_PW).b(&[]).u8(0).b(&[]);
                (None, 0u8)
            }
            Auth::Session(s, attrs) => (Some(s), attrs),
        };
        if let Some(s) = session.as_deref_mut() {
            s.nonce_caller = random(32)?;
            if session_attrs & DECRYPT != 0 {
                cfb_first(&s.key, &s.nonce_caller, &s.nonce_tpm, &mut params, true)?;
            }
            let mut cp = Sha256::new();
            cp.update(&cc.to_be_bytes());
            for (_, name) in handles {
                cp.update(name);
            }
            cp.update(&params);
            let mut m = cp.finish().to_vec();
            m.extend_from_slice(&s.nonce_caller);
            m.extend_from_slice(&s.nonce_tpm);
            m.push(session_attrs);
            let hmac = phai_crypto::mac::hmac_sha256(&s.key, &m);
            let mut a = W::default();
            a.u32(s.handle).b(&s.nonce_caller).u8(session_attrs).b(&hmac);
            w.u32(a.0.len() as u32).raw(&a.0);
        }
        w.raw(&params);
        let size = w.0.len() as u32;
        w.0[2..6].copy_from_slice(&size.to_be_bytes());
        if w.0.len() > MAX_MESSAGE {
            return Err(Error::Bad("a command larger than a TPM takes"));
        }
        let answer = self.t.transmit(&w.0)?;
        if answer.len() > MAX_MESSAGE {
            return Err(Error::Malformed("an answer larger than any TPM sends"));
        }
        let mut r = R::new(&answer);
        let tag = r.u16()?;
        let len = r.u32()? as usize;
        let rc = r.u32()?;
        if len != answer.len() {
            return Err(Error::Malformed("its size field is not its size"));
        }
        if rc != 0 {
            return Err(Error::Rc(rc));
        }
        let mut hs = Vec::with_capacity(out_handles);
        for _ in 0..out_handles {
            hs.push(r.u32()?);
        }
        let mut rparams;
        if tag == ST_SESSIONS {
            let n = r.u32()? as usize;
            rparams = r.take(n)?.to_vec();
            match session {
                None => {
                    // a password's answer: an empty nonce, its attributes, an empty HMAC
                    r.b()?;
                    r.u8()?;
                    r.b()?;
                }
                Some(s) => {
                    let nonce = r.b()?.to_vec();
                    let attrs = r.u8()?;
                    let hmac = r.b()?.to_vec();
                    s.nonce_tpm = nonce;
                    let mut rp = Sha256::new();
                    rp.update(&0u32.to_be_bytes());
                    rp.update(&cc.to_be_bytes());
                    rp.update(&rparams);
                    let mut m = rp.finish().to_vec();
                    m.extend_from_slice(&s.nonce_tpm);
                    m.extend_from_slice(&s.nonce_caller);
                    m.push(attrs);
                    if !same(&phai_crypto::mac::hmac_sha256(&s.key, &m), &hmac) {
                        return Err(Error::BadHmac);
                    }
                    if session_attrs & ENCRYPT != 0 {
                        cfb_first(&s.key, &s.nonce_tpm, &s.nonce_caller, &mut rparams, false)?;
                    }
                }
            }
            if r.left() != 0 {
                return Err(Error::Malformed("more after the sessions"));
            }
        } else {
            if session.is_some() {
                return Err(Error::Malformed("no session in the answer to a command that had one"));
            }
            rparams = r.rest().to_vec();
        }
        Ok((hs, rparams))
    }

    /// The SHA-256 values of these PCRs, in increasing order (TPM2_PCR_Read, Part 3 22.4).
    pub fn pcr_read(&mut self, pcrs: &[u32]) -> Result<Vec<[u8; 32]>> {
        let pcrs = sorted(pcrs);
        let mut out = Vec::new();
        // a TPM gives at most eight digests at a time: asked again for the rest
        for part in pcrs.chunks(8) {
            let (_, p) = self.run(CC_PCR_READ, &[], 0, pcr_selection(part)?, Auth::None)?;
            let mut r = R::new(&p);
            r.u32()?; // pcrUpdateCounter
            let banks = r.u32()?;
            let mut got = Vec::new();
            for _ in 0..banks {
                let alg = r.u16()?;
                let n = r.u8()? as usize;
                let bits = r.take(n)?;
                if alg == ALG_SHA256 {
                    for (i, b) in bits.iter().enumerate() {
                        for bit in 0..8 {
                            if b & (1 << bit) != 0 {
                                got.push((i * 8 + bit) as u32);
                            }
                        }
                    }
                }
            }
            if got != part {
                return Err(Error::NoSha256Bank);
            }
            let count = r.u32()? as usize;
            if count != part.len() {
                return Err(Error::Malformed("not one digest per PCR"));
            }
            for _ in 0..count {
                out.push(r.b()?.try_into().map_err(|_| Error::Malformed("a SHA-256 PCR that is not 32 bytes"))?);
            }
        }
        Ok(out)
    }

    /// The storage key made from the owner's seed (TPM2_CreatePrimary, Part 3 24.1), with an
    /// empty owner password.
    pub fn create_srk(&mut self) -> Result<Srk> {
        let mut p = W::default();
        p.u16(4).u16(0).u16(0); // inSensitive: no password, no data
        p.b(&srk_template());
        p.b(&[]); // outsideInfo
        p.u32(0); // creationPCR
        let owner = handle_name(RH_OWNER);
        let (hs, out) = self.run(CC_CREATE_PRIMARY, &[(RH_OWNER, &owner)], 1, p.0, Auth::Password)?;
        let mut r = R::new(&out);
        let public = r.b()?.to_vec();
        r.b()?; // creationData
        r.b()?; // creationHash
        r.u16()?;
        r.u32()?;
        r.b()?; // creationTicket
        let name = r.b()?.to_vec();
        if name != object_name(&public) {
            return Err(Error::Malformed("the storage key's name is not its public area's"));
        }
        Ok(Srk { handle: hs[0], name, point: ecc_point(&public)? })
    }

    /// A session salted to the storage key (TPM2_StartAuthSession, Part 3 11.1; the salt by
    /// ECDH, Part 1 C.6.1 and 11.4.10.3), with AES-128-CFB and SHA-256.
    pub fn start_session(&mut self, srk: &Srk, kind: u8) -> Result<Session> {
        let nonce_caller = random(32)?;
        let mut peer = vec![4u8];
        peer.extend_from_slice(&srk.point.0);
        peer.extend_from_slice(&srk.point.1);
        let (d, q) = loop {
            let d: [u8; 32] = random(32)?.try_into().unwrap();
            if let Some(q) = phai_crypto::p256::public_key(&d) {
                break (d, q);
            }
        };
        let mut z = phai_crypto::p256::shared(&d, &peer).ok_or(Error::Malformed("the storage key's point is not on P-256"))?;
        let mut salt = kdf::kdfe(&z, "SECRET", &q[1..33], &srk.point.0, 32);
        z.fill(0);
        let mut point = W::default();
        point.b(&q[1..33]).b(&q[33..65]);
        let mut p = W::default();
        p.b(&nonce_caller).b(&point.0).u8(kind).u16(ALG_AES).u16(128).u16(ALG_CFB).u16(ALG_SHA256);
        let res = self.run(CC_START_AUTH_SESSION, &[(srk.handle, &srk.name), (RH_NULL, &handle_name(RH_NULL))], 1, p.0, Auth::None);
        let (hs, out) = match res {
            Ok(x) => x,
            Err(e) => {
                salt.fill(0);
                return Err(e);
            }
        };
        let nonce_tpm = R::new(&out).b()?.to_vec();
        let key = kdf::kdfa(&salt, "ATH", &nonce_tpm, &nonce_caller, 32);
        salt.fill(0);
        Ok(Session { handle: hs[0], key, nonce_tpm, nonce_caller })
    }

    pub fn flush(&mut self, handle: u32) -> Result<()> {
        let mut p = W::default();
        p.u32(handle);
        self.run(CC_FLUSH_CONTEXT, &[], 0, p.0, Auth::None).map(|_| ())
    }

    /// `secret` sealed to the present values of `pcrs` (TPM2_Create, Part 3 12.1), sent in a
    /// salted session with its parameter encrypted.
    pub fn seal(&mut self, secret: &[u8], pcrs: &[u32]) -> Result<Sealed> {
        if secret.is_empty() || secret.len() > MAX_SEALED {
            return Err(Error::Bad("a secret of 1 to 128 bytes"));
        }
        let pcrs = sorted(pcrs);
        let values = self.pcr_read(&pcrs)?;
        let policy = policy_pcr(&pcrs, &values)?;
        let srk = self.create_srk()?;
        let res = (|| {
            let mut s = self.start_session(&srk, SE_HMAC)?;
            let mut sens = W::default();
            sens.b(&[]).b(secret);
            let mut p = W::default();
            p.b(&sens.0).b(&sealed_template(&policy)).b(&[]).u32(0);
            sens.0.fill(0);
            let res = self.run(CC_CREATE, &[(srk.handle, &srk.name)], 0, p.0, Auth::Session(&mut s, DECRYPT));
            let (_, out) = res?;
            let mut r = R::new(&out);
            let private = r.b()?.to_vec();
            let public = r.b()?.to_vec();
            Ok(Sealed { pcrs: pcrs.clone(), srk_name: srk.name.clone(), private, public })
        })();
        let _ = self.flush(srk.handle);
        res
    }

    /// The secret back, if this is the TPM it was sealed with and the PCRs hold the same values
    /// (TPM2_Load, TPM2_PolicyPCR, TPM2_Unseal: Part 3 12.2, 23.7, 12.7), the answer encrypted.
    pub fn unseal(&mut self, sealed: &Sealed) -> Result<Vec<u8>> {
        let srk = self.create_srk()?;
        if !same(&srk.name, &sealed.srk_name) {
            let _ = self.flush(srk.handle);
            return Err(Error::OtherTpm);
        }
        let mut item = None;
        let res = (|| {
            let mut p = W::default();
            p.b(&sealed.private).b(&sealed.public);
            let (hs, out) = self.run(CC_LOAD, &[(srk.handle, &srk.name)], 1, p.0, Auth::Password)?;
            item = Some(hs[0]);
            let name = R::new(&out).b()?.to_vec();
            if name != object_name(&sealed.public) {
                return Err(Error::Malformed("the loaded object's name is not its public area's"));
            }
            let mut s = self.start_session(&srk, SE_POLICY)?;
            let mut p = W::default();
            p.b(&[]).raw(&pcr_selection(&sealed.pcrs)?);
            if let Err(e) = self.run(CC_POLICY_PCR, &[(s.handle, &[])], 0, p.0, Auth::None) {
                let _ = self.flush(s.handle);
                return Err(e);
            }
            let (_, out) = self.run(CC_UNSEAL, &[(hs[0], &name)], 0, Vec::new(), Auth::Session(&mut s, ENCRYPT))?;
            let mut r = R::new(&out);
            Ok(r.b()?.to_vec())
        })();
        if let Some(h) = item {
            let _ = self.flush(h);
        }
        let _ = self.flush(srk.handle);
        res
    }

    /// A PCR extended with a SHA-256 digest (TPM2_PCR_Extend, Part 3 22.2): after the disk is
    /// opened, so nothing later in this boot can unseal the key again.
    pub fn extend(&mut self, pcr: u32, digest: &[u8; 32]) -> Result<()> {
        if pcr > 23 {
            return Err(Error::Bad("a PCR beyond 23"));
        }
        let mut p = W::default();
        p.u32(1).u16(ALG_SHA256).raw(digest);
        self.run(CC_PCR_EXTEND, &[(pcr, &handle_name(pcr))], 0, p.0, Auth::Password).map(|_| ())
    }
}

/// The first parameter's bytes (a TPM2B's, after its size) run through AES-128-CFB with the key
/// and IV of Part 1 21.3: KDFa(sessionKey, "CFB", nonceNewer, nonceOlder, 256 bits).
fn cfb_first(key: &[u8], newer: &[u8], older: &[u8], params: &mut [u8], encrypt: bool) -> Result<()> {
    if params.len() < 2 {
        return Err(Error::Malformed("no parameter to encrypt"));
    }
    let n = u16::from_be_bytes([params[0], params[1]]) as usize;
    let data = params.get_mut(2..2 + n).ok_or(Error::Malformed("its first parameter is shorter than it says"))?;
    let mut kv = kdf::kdfa(key, "CFB", newer, older, 32);
    let k: [u8; 16] = kv[..16].try_into().unwrap();
    let iv: [u8; 16] = kv[16..].try_into().unwrap();
    kdf::cfb(&k, &iv, data, encrypt);
    kv.fill(0);
    Ok(())
}
