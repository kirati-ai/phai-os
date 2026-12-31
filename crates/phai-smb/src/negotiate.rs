//! NEGOTIATE (MS-SMB2 2.2.3, 2.2.4; the server's part 3.3.5.3 and 3.3.5.4): the dialect both
//! sides speak, how messages are signed, and for 3.1.1 the contexts that protect the rest of the
//! sign-in (SHA-512 pre-authentication integrity, 3.3.5.4 and 3.1.4.4).
//!
//! The server always requires signing (SecurityMode SIGNING_REQUIRED): Windows 11 24H2 asks for
//! it too, and an unsigned share can be changed in flight by anyone on the network.

use crate::wire::{self, cmd, status, u16_at, u32_at, Header, HEADER};

/// The dialects, oldest first (2.2.3).
pub mod dialect {
    pub const SMB202: u16 = 0x0202;
    pub const SMB21: u16 = 0x0210;
    pub const SMB30: u16 = 0x0300;
    pub const SMB302: u16 = 0x0302;
    pub const SMB311: u16 = 0x0311;
    /// "SMB 2.???": the answer to an SMB1 negotiate that names SMB 2.1 or later (3.3.5.3.1);
    /// the client then sends SMB2's own NEGOTIATE.
    pub const WILDCARD: u16 = 0x02ff;
}

/// What this server speaks, oldest first.
pub const DIALECTS: [u16; 5] = [dialect::SMB202, dialect::SMB21, dialect::SMB30, dialect::SMB302, dialect::SMB311];

/// SecurityMode (2.2.3, 2.2.4).
pub const SIGNING_ENABLED: u16 = 0x0001;
pub const SIGNING_REQUIRED: u16 = 0x0002;

/// Capabilities (2.2.4).
pub mod cap {
    pub const DFS: u32 = 0x01;
    pub const LEASING: u32 = 0x02;
    pub const LARGE_MTU: u32 = 0x04;
    pub const MULTI_CHANNEL: u32 = 0x08;
    pub const PERSISTENT_HANDLES: u32 = 0x10;
    pub const DIRECTORY_LEASING: u32 = 0x20;
    pub const ENCRYPTION: u32 = 0x40;
}

/// Negotiate context types (2.2.3.1).
pub mod ctx {
    pub const PREAUTH_INTEGRITY: u16 = 0x0001;
    pub const ENCRYPTION: u16 = 0x0002;
    pub const COMPRESSION: u16 = 0x0003;
    pub const NETNAME: u16 = 0x0005;
    pub const TRANSPORT: u16 = 0x0006;
    pub const RDMA_TRANSFORM: u16 = 0x0007;
    pub const SIGNING: u16 = 0x0008;
}

/// Pre-authentication integrity's hash: SHA-512 (2.2.3.1.1), the only one defined.
pub const SHA512: u16 = 0x0001;

/// Ciphers (2.2.3.1.2).
pub mod cipher {
    pub const AES128_CCM: u16 = 0x0001;
    pub const AES128_GCM: u16 = 0x0002;
    pub const AES256_CCM: u16 = 0x0003;
    pub const AES256_GCM: u16 = 0x0004;
}

/// The ciphers this server seals with (seal.rs); the client's order decides among them.
pub const CIPHERS: [u16; 4] = [cipher::AES128_GCM, cipher::AES128_CCM, cipher::AES256_GCM, cipher::AES256_CCM];

/// Signing algorithms (2.2.3.1.7).
pub mod sign {
    pub const HMAC_SHA256: u16 = 0x0000;
    pub const AES_CMAC: u16 = 0x0001;
    pub const AES_GMAC: u16 = 0x0002;
}

/// The signing algorithms of 3.1.1, the server's preference first: GMAC is the fastest.
pub const SIGNING: [u16; 2] = [sign::AES_GMAC, sign::AES_CMAC];

/// STATUS_SMB_NO_PREAUTH_INTEGRITY_HASH_OVERLAP (MS-ERREF 2.3.1).
pub const NO_PREAUTH_OVERLAP: u32 = 0xc05d_0000;

/// A client's NEGOTIATE (2.2.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    pub dialects: Vec<u16>,
    pub security_mode: u16,
    pub capabilities: u32,
    pub client_guid: [u8; 16],
    /// 3.1.1's pre-authentication integrity: the hashes offered (None: no such context).
    pub preauth: Option<Vec<u16>>,
    /// The ciphers offered (None: no such context).
    pub ciphers: Option<Vec<u16>>,
    /// The signing algorithms offered (None: no such context: AES-CMAC for 3.x).
    pub signing: Option<Vec<u16>>,
}

/// The most dialects or contexts read: real clients send 5 dialects and 4-6 contexts; a list of
/// thousands is someone trying the server, refused at once.
const MAX_LIST: usize = 64;

/// A list of `count` 16-bit values at `at`.
fn list(b: &[u8], at: usize, count: usize) -> Option<Vec<u16>> {
    if count > MAX_LIST {
        return None;
    }
    (0..count).map(|i| u16_at(b, at + 2 * i)).collect()
}

/// The request in `msg` (header and body), or the status to refuse it with.
pub fn parse(msg: &[u8]) -> Result<Request, u32> {
    let b = msg.get(HEADER..).ok_or(status::INVALID_PARAMETER)?;
    let bad = status::INVALID_PARAMETER;
    if u16_at(b, 0) != Some(36) {
        return Err(bad);
    }
    let count = u16_at(b, 2).ok_or(bad)? as usize;
    if count == 0 {
        return Err(bad);
    }
    let mut r = Request {
        dialects: list(b, 36, count).ok_or(bad)?,
        security_mode: u16_at(b, 4).ok_or(bad)?,
        capabilities: u32_at(b, 8).ok_or(bad)?,
        client_guid: b.get(12..28).ok_or(bad)?.try_into().map_err(|_| bad)?,
        ..Request::default()
    };
    if r.dialects.contains(&dialect::SMB311) {
        let offset = u32_at(b, 28).ok_or(bad)? as usize;
        let n = u16_at(b, 32).ok_or(bad)? as usize;
        if n > MAX_LIST {
            return Err(bad);
        }
        // contexts: from the header's start, each on an 8-byte boundary
        let mut at = offset;
        for _ in 0..n {
            at = at.next_multiple_of(8);
            let kind = u16_at(msg, at).ok_or(bad)?;
            let len = u16_at(msg, at + 2).ok_or(bad)? as usize;
            let data = msg.get(at + 8..at + 8 + len).ok_or(bad)?;
            match kind {
                ctx::PREAUTH_INTEGRITY => {
                    if r.preauth.is_some() {
                        return Err(bad);
                    }
                    let hashes = list(data, 4, u16_at(data, 0).ok_or(bad)? as usize).ok_or(bad)?;
                    let salt = u16_at(data, 2).ok_or(bad)? as usize;
                    if hashes.is_empty() || data.len() < 4 + 2 * hashes.len() + salt {
                        return Err(bad);
                    }
                    r.preauth = Some(hashes);
                }
                ctx::ENCRYPTION => {
                    if r.ciphers.is_some() {
                        return Err(bad);
                    }
                    let c = list(data, 2, u16_at(data, 0).ok_or(bad)? as usize).ok_or(bad)?;
                    if c.is_empty() {
                        return Err(bad);
                    }
                    r.ciphers = Some(c);
                }
                ctx::SIGNING => {
                    if r.signing.is_some() {
                        return Err(bad);
                    }
                    let s = list(data, 2, u16_at(data, 0).ok_or(bad)? as usize).ok_or(bad)?;
                    if s.is_empty() {
                        return Err(bad);
                    }
                    r.signing = Some(s);
                }
                // compression, the server's name, transport and RDMA: not used; read past
                _ => {}
            }
            at += 8 + len;
        }
    }
    Ok(r)
}

/// What the server answers with: what it knows of itself.
#[derive(Debug, Clone)]
pub struct Offer {
    /// The server's GUID, the same on every start (kept in /var/lib/phai-smb/guid).
    pub guid: [u8; 16],
    /// Now, as a FILETIME.
    pub now: u64,
    /// 3.1.1's salt: 32 random bytes for each NEGOTIATE.
    pub salt: [u8; 32],
}

/// What both sides agreed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreed {
    pub dialect: u16,
    /// How messages are signed: HMAC-SHA256 for 2.x, AES-CMAC for 3.0 and 3.0.2, and for 3.1.1
    /// what the SIGNING context chose (AES-CMAC without it).
    pub signing: u16,
    /// The cipher (3.1.1's ENCRYPTION context; 0: none).
    pub cipher: u16,
    pub client_guid: [u8; 16],
    pub client_security_mode: u16,
    pub client_capabilities: u32,
}

/// A context in the answer: type, data, padded to 8 bytes by the caller.
fn context(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut c = kind.to_le_bytes().to_vec();
    c.extend_from_slice(&(data.len() as u16).to_le_bytes());
    c.extend_from_slice(&[0; 4]);
    c.extend_from_slice(data);
    c
}

/// The response body (2.2.4) for `dialect`, with the server's SPNEGO offer and `contexts`.
fn body(dialect: u16, offer: &Offer, contexts: &[Vec<u8>], encryption: bool) -> Vec<u8> {
    let blob = crate::der::server_init();
    let caps = if dialect >= dialect::SMB21 && dialect != dialect::WILDCARD { cap::LARGE_MTU } else { 0 } | if encryption { cap::ENCRYPTION } else { 0 };
    let io = if caps & cap::LARGE_MTU != 0 { wire::MAX_IO } else { 65536 };
    let mut b = Vec::with_capacity(128 + blob.len());
    b.extend_from_slice(&65u16.to_le_bytes());
    b.extend_from_slice(&(SIGNING_ENABLED | SIGNING_REQUIRED).to_le_bytes());
    b.extend_from_slice(&dialect.to_le_bytes());
    b.extend_from_slice(&(contexts.len() as u16).to_le_bytes());
    b.extend_from_slice(&offer.guid);
    b.extend_from_slice(&caps.to_le_bytes());
    for _ in 0..3 {
        b.extend_from_slice(&io.to_le_bytes()); // MaxTransactSize, MaxReadSize, MaxWriteSize
    }
    b.extend_from_slice(&offer.now.to_le_bytes());
    b.extend_from_slice(&0u64.to_le_bytes()); // ServerStartTime: 0, as 2.2.4 says
    b.extend_from_slice(&((HEADER + 64) as u16).to_le_bytes()); // the blob, from the header
    b.extend_from_slice(&(blob.len() as u16).to_le_bytes());
    let offset_at = b.len();
    b.extend_from_slice(&0u32.to_le_bytes()); // NegotiateContextOffset, filled below
    b.extend_from_slice(&blob);
    if !contexts.is_empty() {
        while (HEADER + b.len()) % 8 != 0 {
            b.push(0);
        }
        let offset = (HEADER + b.len()) as u32;
        b[offset_at..offset_at + 4].copy_from_slice(&offset.to_le_bytes());
        for (i, c) in contexts.iter().enumerate() {
            b.extend_from_slice(c);
            if i + 1 < contexts.len() {
                while (HEADER + b.len()) % 8 != 0 {
                    b.push(0);
                }
            }
        }
    }
    b
}

/// The server's answer to a client's NEGOTIATE (3.3.5.4): what was agreed and the response
/// body, or the status to refuse it with.
pub fn answer(req: &Request, offer: &Offer) -> Result<(Agreed, Vec<u8>), u32> {
    let d = DIALECTS.iter().rev().find(|d| req.dialects.contains(d)).copied().ok_or(status::NOT_SUPPORTED)?;
    let mut contexts = Vec::new();
    let (mut signing, mut cipher) = (if d >= dialect::SMB30 { sign::AES_CMAC } else { sign::HMAC_SHA256 }, 0u16);
    if d == dialect::SMB311 {
        let hashes = req.preauth.as_ref().ok_or(status::INVALID_PARAMETER)?;
        if !hashes.contains(&SHA512) {
            return Err(NO_PREAUTH_OVERLAP);
        }
        let mut p = 1u16.to_le_bytes().to_vec();
        p.extend_from_slice(&32u16.to_le_bytes());
        p.extend_from_slice(&SHA512.to_le_bytes());
        p.extend_from_slice(&offer.salt);
        contexts.push(context(ctx::PREAUTH_INTEGRITY, &p));
        if let Some(c) = &req.ciphers {
            // the client's order, first one this server has
            cipher = c.iter().find(|x| CIPHERS.contains(x)).copied().unwrap_or(0);
            let mut e = 1u16.to_le_bytes().to_vec();
            e.extend_from_slice(&cipher.to_le_bytes());
            contexts.push(context(ctx::ENCRYPTION, &e));
        }
        if let Some(s) = &req.signing {
            signing = SIGNING.iter().find(|x| s.contains(x)).copied().unwrap_or(sign::AES_CMAC);
            let mut g = 1u16.to_le_bytes().to_vec();
            g.extend_from_slice(&signing.to_le_bytes());
            contexts.push(context(ctx::SIGNING, &g));
        }
    }
    // 3.0 and 3.0.2 encrypt with AES-128-CCM when both say so by the capability (3.3.5.4);
    // 3.1.1 by its context above
    let cap30 = (d == dialect::SMB30 || d == dialect::SMB302) && req.capabilities & cap::ENCRYPTION != 0;
    if cap30 {
        cipher = self::cipher::AES128_CCM;
    }
    let agreed = Agreed { dialect: d, signing, cipher, client_guid: req.client_guid, client_security_mode: req.security_mode, client_capabilities: req.capabilities };
    Ok((agreed, body(d, offer, &contexts, cap30)))
}

/// An SMB1 NEGOTIATE (MS-CIFS 2.2.4.52.1) read for SMB2's names (3.3.5.3.1): the dialect to
/// answer with in SMB2, or None when it names no SMB2 (an SMB1-only client: the connection ends,
/// as SMB1 is not spoken; it was retired for its holes).
pub fn smb1(msg: &[u8]) -> Option<u16> {
    // header 32 bytes: 0xFF 'SMB', command 0x72 at 4; then WordCount (0), ByteCount, dialects
    if msg.len() < 35 || msg[..4] != wire::PROTOCOL1 || msg[4] != 0x72 {
        return None;
    }
    let words = msg[32] as usize;
    let at = 33 + 2 * words;
    let count = u16_at(msg, at)? as usize;
    let bytes = msg.get(at + 2..at + 2 + count)?;
    let names: Vec<&[u8]> = bytes.split(|&c| c == 0).filter_map(|s| s.strip_prefix(&[0x02])).collect();
    if names.iter().any(|n| *n == b"SMB 2.???") {
        Some(dialect::WILDCARD)
    } else if names.iter().any(|n| *n == b"SMB 2.002") {
        Some(dialect::SMB202)
    } else {
        None
    }
}

/// The answer to an SMB1 NEGOTIATE that names SMB2: SMB2's NEGOTIATE response (3.3.5.3.1),
/// message id 0, with `dialect` (2.??? or 2.0.2).
pub fn smb1_answer(dialect: u16, offer: &Offer) -> Vec<u8> {
    let h = Header { command: cmd::NEGOTIATE, credits: 1, flags: wire::flags::SERVER_TO_REDIR, ..Header::default() };
    wire::message(&h, &body(dialect, offer, &[], false))
}

/// SHA-512 pre-authentication integrity (3.3.5.4, 3.3.5.5): each message of the
/// NEGOTIATE and SESSION_SETUP exchange hashed into the last value, from 64 zero bytes; the
/// session's keys are made from the final one, so a message changed in flight breaks the sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preauth(pub [u8; 64]);

impl Default for Preauth {
    fn default() -> Preauth {
        Preauth([0; 64])
    }
}

impl Preauth {
    /// The next value: SHA-512(the last value || the whole message, header and body).
    pub fn add(&mut self, msg: &[u8]) {
        let mut h = phai_crypto::sha512::Sha512::new();
        h.update(&self.0);
        h.update(msg);
        self.0 = h.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{message, Header};

    /// A NEGOTIATE as Windows 11 sends it (2.2.3): five dialects, signing enabled, and for 3.1.1
    /// the preauth, encryption, signing and netname contexts.
    fn windows_like(dialects: &[u16], contexts: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let h = Header { command: cmd::NEGOTIATE, credits: 31, ..Header::default() };
        let mut b = 36u16.to_le_bytes().to_vec();
        b.extend_from_slice(&(dialects.len() as u16).to_le_bytes());
        b.extend_from_slice(&SIGNING_ENABLED.to_le_bytes());
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&0x7fu32.to_le_bytes());
        b.extend_from_slice(&[0x11; 16]);
        let offset_at = b.len();
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&(contexts.len() as u16).to_le_bytes());
        b.extend_from_slice(&[0, 0]);
        for d in dialects {
            b.extend_from_slice(&d.to_le_bytes());
        }
        if !contexts.is_empty() {
            while (HEADER + b.len()) % 8 != 0 {
                b.push(0);
            }
            let off = (HEADER + b.len()) as u32;
            b[offset_at..offset_at + 4].copy_from_slice(&off.to_le_bytes());
            for (i, (k, d)) in contexts.iter().enumerate() {
                b.extend_from_slice(&context(*k, d));
                if i + 1 < contexts.len() {
                    while (HEADER + b.len()) % 8 != 0 {
                        b.push(0);
                    }
                }
            }
        }
        message(&h, &b)
    }

    fn preauth_ctx() -> (u16, Vec<u8>) {
        let mut p = vec![1, 0, 32, 0, 1, 0];
        p.extend_from_slice(&[0x5a; 32]);
        (ctx::PREAUTH_INTEGRITY, p)
    }

    fn offer() -> Offer {
        Offer { guid: [0x22; 16], now: crate::filetime(1_765_000_000, 0), salt: [0x33; 32] }
    }

    #[test]
    fn windows_11_gets_3_1_1_with_gmac() {
        let msg = windows_like(
            &DIALECTS,
            &[preauth_ctx(), (ctx::ENCRYPTION, vec![4, 0, 4, 0, 2, 0, 3, 0, 1, 0]), (ctx::NETNAME, "phai".encode_utf16().flat_map(|c| c.to_le_bytes()).collect()), (ctx::SIGNING, vec![3, 0, 2, 0, 1, 0, 0, 0])],
        );
        let req = parse(&msg).unwrap();
        assert_eq!(req.dialects, DIALECTS.to_vec());
        assert_eq!(req.preauth, Some(vec![SHA512]));
        assert_eq!(req.ciphers, Some(vec![4, 2, 3, 1]));
        assert_eq!(req.signing, Some(vec![2, 1, 0]));
        let (a, body) = answer(&req, &offer()).unwrap();
        assert_eq!(a.dialect, dialect::SMB311);
        assert_eq!(a.signing, sign::AES_GMAC);
        assert_eq!(a.cipher, cipher::AES256_GCM, "the client's first that the server has");
        // the response's layout (2.2.4)
        assert_eq!(u16_at(&body, 0), Some(65));
        assert_eq!(u16_at(&body, 2), Some(SIGNING_ENABLED | SIGNING_REQUIRED));
        assert_eq!(u16_at(&body, 4), Some(dialect::SMB311));
        assert_eq!(u16_at(&body, 6), Some(3), "preauth, encryption and signing answered; netname is not");
        assert_eq!(&body[8..24], &[0x22; 16]);
        assert_eq!(u32_at(&body, 24), Some(cap::LARGE_MTU));
        assert_eq!(u32_at(&body, 32), Some(wire::MAX_IO));
        let (boff, blen) = (u16_at(&body, 56).unwrap() as usize, u16_at(&body, 58).unwrap() as usize);
        assert_eq!(boff, 128);
        let whole = [&Header::default().write()[..], &body].concat();
        assert_eq!(&whole[boff..boff + blen], &crate::der::server_init()[..]);
        let coff = u32_at(&body, 60).unwrap() as usize;
        assert_eq!(coff % 8, 0, "contexts start on an 8-byte boundary");
        assert!(coff >= boff + blen);
        // the first context: SHA-512 with the server's 32-byte salt
        assert_eq!(u16_at(&whole, coff), Some(ctx::PREAUTH_INTEGRITY));
        assert_eq!(u16_at(&whole, coff + 2), Some(38));
        assert_eq!(&whole[coff + 8..coff + 14], &[1, 0, 32, 0, 1, 0]);
        assert_eq!(&whole[coff + 14..coff + 46], &[0x33; 32]);
        // the next on its own boundary: ENCRYPTION with AES-256-GCM, then SIGNING with GMAC
        let c2 = (coff + 46).next_multiple_of(8);
        assert_eq!(&whole[c2..c2 + 12], &[2, 0, 4, 0, 0, 0, 0, 0, 1, 0, 4, 0]);
        let c3 = (c2 + 12).next_multiple_of(8);
        assert_eq!(&whole[c3..c3 + 12], &[8, 0, 4, 0, 0, 0, 0, 0, 1, 0, 2, 0]);
        assert_eq!(whole.len(), c3 + 12, "nothing after the last context");
    }

    #[test]
    fn older_clients_get_their_best() {
        let (a, body) = answer(&parse(&windows_like(&[0x0202, 0x0210, 0x0300, 0x0302], &[])).unwrap(), &offer()).unwrap();
        assert_eq!((a.dialect, a.signing), (dialect::SMB302, sign::AES_CMAC));
        assert_eq!(u16_at(&body, 6), Some(0));
        assert_eq!(u32_at(&body, 60), Some(0), "no contexts before 3.1.1");
        // Windows 7: 2.0.2 and 2.1, HMAC-SHA256
        let (a, _) = answer(&parse(&windows_like(&[0x0202, 0x0210], &[])).unwrap(), &offer()).unwrap();
        assert_eq!((a.dialect, a.signing), (dialect::SMB21, sign::HMAC_SHA256));
        // Vista: 2.0.2 only, 64 KiB at a time
        let (a, body) = answer(&parse(&windows_like(&[0x0202], &[])).unwrap(), &offer()).unwrap();
        assert_eq!(a.dialect, dialect::SMB202);
        assert_eq!((u32_at(&body, 24), u32_at(&body, 32)), (Some(0), Some(65536)));
        // 3.1.1 without a SIGNING context: AES-CMAC
        let (a, _) = answer(&parse(&windows_like(&[0x0311], &[preauth_ctx()])).unwrap(), &offer()).unwrap();
        assert_eq!((a.dialect, a.signing), (dialect::SMB311, sign::AES_CMAC));
    }

    #[test]
    fn what_is_refused() {
        // no dialect in common, none at all, a wrong structure size, a cut message
        assert_eq!(answer(&parse(&windows_like(&[0x0201, 0x0400], &[])).unwrap(), &offer()).err(), Some(status::NOT_SUPPORTED));
        assert_eq!(parse(&windows_like(&[], &[])).err(), Some(status::INVALID_PARAMETER));
        let mut m = windows_like(&[0x0311], &[preauth_ctx()]);
        let cut = m[..m.len() - 10].to_vec();
        assert_eq!(parse(&cut).err(), Some(status::INVALID_PARAMETER), "a context past the end");
        m[HEADER] = 35;
        assert_eq!(parse(&m).err(), Some(status::INVALID_PARAMETER));
        // 3.1.1 without pre-authentication integrity, or without SHA-512 in it
        assert_eq!(answer(&parse(&windows_like(&[0x0311], &[])).unwrap(), &offer()).err(), Some(status::INVALID_PARAMETER));
        let mut p = preauth_ctx();
        p.1[4] = 7;
        assert_eq!(answer(&parse(&windows_like(&[0x0311], &[p])).unwrap(), &offer()).err(), Some(NO_PREAUTH_OVERLAP));
        // the same context twice, an empty cipher list
        assert_eq!(parse(&windows_like(&[0x0311], &[preauth_ctx(), preauth_ctx()])).err(), Some(status::INVALID_PARAMETER));
        assert_eq!(parse(&windows_like(&[0x0311], &[preauth_ctx(), (ctx::ENCRYPTION, vec![0, 0])])).err(), Some(status::INVALID_PARAMETER));
        // thousands of dialects: refused without reading them
        let many: Vec<u16> = (0..1000).collect();
        assert_eq!(parse(&windows_like(&many, &[])).err(), Some(status::INVALID_PARAMETER));
    }

    #[test]
    fn an_smb1_negotiate_moves_up() {
        fn smb1_msg(names: &[&str]) -> Vec<u8> {
            let mut m = wire::PROTOCOL1.to_vec();
            m.push(0x72);
            m.extend_from_slice(&[0; 27]); // the rest of the 32-byte header
            m.push(0); // WordCount
            let bytes: Vec<u8> = names.iter().flat_map(|n| [&[2u8][..], n.as_bytes(), &[0]].concat()).collect();
            m.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            m.extend_from_slice(&bytes);
            m
        }
        assert_eq!(smb1(&smb1_msg(&["NT LM 0.12", "SMB 2.002", "SMB 2.???"])), Some(dialect::WILDCARD));
        assert_eq!(smb1(&smb1_msg(&["NT LM 0.12", "SMB 2.002"])), Some(dialect::SMB202));
        assert_eq!(smb1(&smb1_msg(&["PC NETWORK PROGRAM 1.0", "NT LM 0.12"])), None, "SMB1 only: not spoken");
        assert_eq!(smb1(&smb1_msg(&["SMB 2.???"])[..36]), None, "cut short");
        let a = smb1_answer(dialect::WILDCARD, &offer());
        let h = Header::parse(&a).unwrap();
        assert_eq!((h.command, h.message_id, h.flags), (cmd::NEGOTIATE, 0, wire::flags::SERVER_TO_REDIR));
        assert_eq!(u16_at(&a, HEADER + 4), Some(dialect::WILDCARD));
    }

    #[test]
    fn preauth_chains_sha_512() {
        let mut p = Preauth::default();
        p.add(b"abc");
        // SHA-512(64 zero bytes || "abc"), by Python's hashlib
        assert_eq!(phai_crypto::hex(&p.0[..8]), "7682b6b84c6f6925");
    }
}
