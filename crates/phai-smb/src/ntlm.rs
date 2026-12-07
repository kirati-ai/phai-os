//! NTLM (MS-NLMP), the server's side, NTLMv2 only: how a Windows, macOS or Linux client signs
//! in to a Phai Server that is no domain member. The client's NEGOTIATE is read, a CHALLENGE
//! written, and its AUTHENTICATE checked against the person's NT hash (MS-NLMP 3.2.5.1.2,
//! 3.3.2). NTLMv1, LM and anonymous sign-ins are refused: they are broken or open (docs/smb.md).

use phai_crypto::md::{hmac_md5, md4};

/// NegotiateFlags (MS-NLMP 2.2.2.5).
pub mod flag {
    pub const UNICODE: u32 = 0x0000_0001;
    pub const REQUEST_TARGET: u32 = 0x0000_0004;
    pub const SIGN: u32 = 0x0000_0010;
    pub const SEAL: u32 = 0x0000_0020;
    pub const NTLM: u32 = 0x0000_0200;
    pub const ANONYMOUS: u32 = 0x0000_0800;
    pub const ALWAYS_SIGN: u32 = 0x0000_8000;
    pub const TARGET_TYPE_SERVER: u32 = 0x0002_0000;
    pub const EXTENDED_SESSIONSECURITY: u32 = 0x0008_0000;
    pub const TARGET_INFO: u32 = 0x0080_0000;
    pub const VERSION: u32 = 0x0200_0000;
    pub const N128: u32 = 0x2000_0000;
    pub const KEY_EXCH: u32 = 0x4000_0000;
    pub const N56: u32 = 0x8000_0000;
}

/// AV_PAIR ids (2.2.2.1).
mod av {
    pub const EOL: u16 = 0;
    pub const NB_COMPUTER: u16 = 1;
    pub const NB_DOMAIN: u16 = 2;
    pub const DNS_COMPUTER: u16 = 3;
    pub const DNS_DOMAIN: u16 = 4;
    pub const FLAGS: u16 = 6;
    pub const TIMESTAMP: u16 = 7;
}

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

/// The NT hash: MD4 of the password in UTF-16LE (MS-NLMP 3.3.1). Kept for each person allowed
/// to use the shares, root only, because NTLM cannot be checked against /etc/shadow's SHA-512.
pub fn nt_hash(password: &str) -> [u8; 16] {
    md4(&utf16(password))
}

pub(crate) fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect()
}

/// NTOWFv2 (3.3.2): HMAC-MD5 of the user's name in capitals and the domain as the client sent it.
pub(crate) fn ntowfv2(nt: &[u8; 16], user: &str, domain: &str) -> [u8; 16] {
    hmac_md5(nt, &[utf16(&user.to_uppercase()), utf16(domain)].concat())
}

/// RC4, only for NTLM's key exchange (3.1.5.1.2: the client's random session key, sealed).
pub(crate) fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// A field of the payload: its length and offset at `at` (2.2.1: Len, MaxLen, BufferOffset).
fn field(msg: &[u8], at: usize) -> Option<&[u8]> {
    let len = u16_at(msg, at)? as usize;
    let off = u32_at(msg, at + 4)? as usize;
    msg.get(off..off.checked_add(len)?)
}

/// A client's NEGOTIATE_MESSAGE (2.2.1.1): its flags.
pub fn read_negotiate(msg: &[u8]) -> Option<u32> {
    if msg.get(..8)? != SIGNATURE || u32_at(msg, 8)? != 1 {
        return None;
    }
    u32_at(msg, 12)
}

/// The flags of the server's CHALLENGE: what it always does, and what the client asked for of
/// what may be agreed (3.2.5.1.1).
pub fn challenge_flags(client: u32) -> u32 {
    let always = flag::UNICODE | flag::REQUEST_TARGET | flag::NTLM | flag::ALWAYS_SIGN | flag::TARGET_TYPE_SERVER | flag::TARGET_INFO | flag::EXTENDED_SESSIONSECURITY;
    let agreed = client & (flag::SIGN | flag::SEAL | flag::VERSION | flag::N128 | flag::KEY_EXCH | flag::N56);
    always | agreed
}

/// The server's CHALLENGE_MESSAGE (2.2.1.2): its random `challenge`, the machine's `name` (the
/// NetBIOS name, at most 15 letters, in capitals; it stands for the domain too, as a server in
/// a workgroup does), and the time as a FILETIME.
pub fn challenge(client_flags: u32, challenge: [u8; 8], name: &str, time: u64) -> Vec<u8> {
    let flags = challenge_flags(client_flags);
    let nb: String = name.to_uppercase().chars().take(15).collect();
    let dns = name.to_lowercase();
    let pair = |id: u16, v: &[u8]| [&id.to_le_bytes()[..], &(v.len() as u16).to_le_bytes(), v].concat();
    let info = [
        pair(av::NB_DOMAIN, &utf16(&nb)),
        pair(av::NB_COMPUTER, &utf16(&nb)),
        pair(av::DNS_DOMAIN, &utf16(&dns)),
        pair(av::DNS_COMPUTER, &utf16(&dns)),
        pair(av::TIMESTAMP, &time.to_le_bytes()),
        pair(av::EOL, &[]),
    ]
    .concat();
    let target = utf16(&nb);
    let mut m = SIGNATURE.to_vec();
    m.extend_from_slice(&2u32.to_le_bytes());
    let target_at = 56u32;
    let info_at = target_at + target.len() as u32;
    m.extend_from_slice(&(target.len() as u16).to_le_bytes());
    m.extend_from_slice(&(target.len() as u16).to_le_bytes());
    m.extend_from_slice(&target_at.to_le_bytes());
    m.extend_from_slice(&flags.to_le_bytes());
    m.extend_from_slice(&challenge);
    m.extend_from_slice(&[0; 8]);
    m.extend_from_slice(&(info.len() as u16).to_le_bytes());
    m.extend_from_slice(&(info.len() as u16).to_le_bytes());
    m.extend_from_slice(&info_at.to_le_bytes());
    // Version (2.2.2.10): 10.0, build 0, NTLM revision 15
    m.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 15]);
    m.extend_from_slice(&target);
    m.extend_from_slice(&info);
    m
}

/// A client's AUTHENTICATE_MESSAGE (2.2.1.3), read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Auth {
    pub flags: u32,
    pub user: String,
    pub domain: String,
    pub workstation: String,
    pub nt: Vec<u8>,
    pub lm: Vec<u8>,
    pub key: Vec<u8>,
    /// The MIC (bytes 72..88), when the client's AV pairs say it sent one (MsvAvFlags 0x2).
    pub mic: Option<[u8; 16]>,
}

fn text(b: &[u8], unicode: bool) -> String {
    if unicode {
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

/// The AV pairs inside an NTLMv2 response (after NTProofStr and the 28 bytes before them).
fn av_flags(nt: &[u8]) -> u32 {
    let mut at = 16 + 28;
    while let (Some(id), Some(len)) = (u16_at(nt, at), u16_at(nt, at + 2)) {
        if id == av::EOL {
            break;
        }
        if id == av::FLAGS {
            return u32_at(nt, at + 4).unwrap_or(0);
        }
        at += 4 + len as usize;
    }
    0
}

pub fn read_authenticate(msg: &[u8]) -> Option<Auth> {
    if msg.get(..8)? != SIGNATURE || u32_at(msg, 8)? != 3 {
        return None;
    }
    let flags = u32_at(msg, 60)?;
    let unicode = flags & flag::UNICODE != 0;
    let nt = field(msg, 20)?.to_vec();
    let mic = if av_flags(&nt) & 0x2 != 0 { Some(msg.get(72..88)?.try_into().ok()?) } else { None };
    Some(Auth {
        flags,
        lm: field(msg, 12)?.to_vec(),
        domain: text(field(msg, 28)?, unicode),
        user: text(field(msg, 36)?, unicode),
        workstation: text(field(msg, 44)?, unicode),
        key: field(msg, 52)?.to_vec(),
        nt,
        mic,
    })
}

/// Why a sign-in is refused (all are STATUS_LOGON_FAILURE to the client: it learns nothing more).
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No name, no response: a guest. Not allowed.
    Anonymous,
    /// NTLMv1 or LM (a 24-byte response): broken, refused.
    NotV2,
    /// The proof does not match the person's hash.
    WrongPassword,
    /// The MIC does not match: the messages were changed on the way.
    BadMic,
}

/// Checks `auth` (whose whole message is `msg`) against the person's NT hash and the server's
/// challenge; `negotiate` and `challenge` are the two earlier messages, for the MIC. The
/// session key both sides now hold (ExportedSessionKey, 3.2.5.1.2), or why not.
pub fn check(auth: &Auth, msg: &[u8], nt: &[u8; 16], server_challenge: &[u8; 8], negotiate: &[u8], challenge: &[u8]) -> Result<[u8; 16], Refused> {
    if auth.user.is_empty() || auth.flags & flag::ANONYMOUS != 0 {
        return Err(Refused::Anonymous);
    }
    if auth.nt.len() < 16 + 28 {
        return Err(Refused::NotV2);
    }
    let owf = ntowfv2(nt, &auth.user, &auth.domain);
    let proof = hmac_md5(&owf, &[&server_challenge[..], &auth.nt[16..]].concat());
    if !same(&proof, &auth.nt[..16]) {
        return Err(Refused::WrongPassword);
    }
    let base = hmac_md5(&owf, &proof);
    let exported: [u8; 16] = if auth.flags & flag::KEY_EXCH != 0 && auth.key.len() == 16 { rc4(&base, &auth.key).try_into().unwrap() } else { base };
    if let Some(mic) = auth.mic {
        let mut zeroed = msg.to_vec();
        zeroed[72..88].fill(0);
        let want = hmac_md5(&exported, &[negotiate, challenge, &zeroed].concat());
        if !same(&want, &mic) {
            return Err(Refused::BadMic);
        }
    }
    Ok(exported)
}

/// NTLM's MIC over `message` (GSS_GetMIC with extended session security, MS-NLMP 3.4.4.2),
/// with sequence number `seq`, by the server (`server`) or the client: what SPNEGO's
/// mechListMIC carries (MS-SPNG 3.1.5.1). A fresh RC4 each time: SMB uses it once each way.
pub fn gss_mic(key: &[u8; 16], flags: u32, server: bool, seq: u32, message: &[u8]) -> [u8; 16] {
    let (sign_magic, seal_magic): (&[u8], &[u8]) = if server {
        (b"session key to server-to-client signing key magic constant\0", b"session key to server-to-client sealing key magic constant\0")
    } else {
        (b"session key to client-to-server signing key magic constant\0", b"session key to client-to-server sealing key magic constant\0")
    };
    let sign_key = phai_crypto::md::md5(&[&key[..], sign_magic].concat());
    let seal_part = if flags & flag::N128 != 0 { &key[..] } else if flags & flag::N56 != 0 { &key[..7] } else { &key[..5] };
    let seal_key = phai_crypto::md::md5(&[seal_part, seal_magic].concat());
    let mac = hmac_md5(&sign_key, &[&seq.to_le_bytes()[..], message].concat());
    let mut sum = mac[..8].to_vec();
    if flags & flag::KEY_EXCH != 0 {
        sum = rc4(&seal_key, &sum);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&1u32.to_le_bytes());
    out[4..12].copy_from_slice(&sum);
    out[12..].copy_from_slice(&seq.to_le_bytes());
    out
}

/// Equal, in time that does not depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_crypto::hex;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// MS-NLMP 4.2.4's NTLMv2 example: the client's response (NTProofStr + temp).
    fn example_nt(extra_av: &[u8]) -> Vec<u8> {
        let pair = |id: u16, v: &[u8]| [&id.to_le_bytes()[..], &(v.len() as u16).to_le_bytes(), v].concat();
        let av = [extra_av.to_vec(), pair(av::NB_DOMAIN, &utf16("Domain")), pair(av::NB_COMPUTER, &utf16("Server")), pair(av::EOL, &[])].concat();
        let temp = [&[1u8, 1, 0, 0, 0, 0, 0, 0][..], &[0; 8], &[0xaa; 8], &[0; 4], &av, &[0; 4]].concat();
        let owf = ntowfv2(&nt_hash("Password"), "User", "Domain");
        let proof = hmac_md5(&owf, &[&unhex("0123456789abcdef")[..], &temp].concat());
        [&proof[..], &temp].concat()
    }

    /// An AUTHENTICATE_MESSAGE with these fields, the payload from byte 88.
    fn authenticate(flags: u32, user: &str, domain: &str, nt: &[u8], key: &[u8], mic: [u8; 16]) -> Vec<u8> {
        let parts = [vec![], nt.to_vec(), utf16(domain), utf16(user), utf16("WS"), key.to_vec()];
        let mut m = SIGNATURE.to_vec();
        m.extend_from_slice(&3u32.to_le_bytes());
        let mut at = 88u32;
        for p in &parts {
            m.extend_from_slice(&(p.len() as u16).to_le_bytes());
            m.extend_from_slice(&(p.len() as u16).to_le_bytes());
            m.extend_from_slice(&at.to_le_bytes());
            at += p.len() as u32;
        }
        m.extend_from_slice(&flags.to_le_bytes());
        m.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 15]);
        m.extend_from_slice(&mic);
        for p in &parts {
            m.extend_from_slice(p);
        }
        m
    }

    #[test]
    fn ms_nlmp_4_2_4() {
        // the spec's values, also worked out separately in Python (server/HANDOFF.md)
        assert_eq!(hex(&nt_hash("Password")), "a4f49c406510bdcab6824ee7c30fd852");
        assert_eq!(hex(&ntowfv2(&nt_hash("Password"), "User", "Domain")), "0c868a403bfd7a93a3001ef22ef02e3f");
        let nt = example_nt(&[]);
        assert_eq!(hex(&nt[..16]), "68cd0ab851e51c96aabc927bebef6a1c");
        assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "bbf316e8d940af0ad3");
        // the client's random session key 55×16, sealed under SessionBaseKey
        let sealed = unhex("c5dad2544fc9799094ce1ce90bc9d03e");
        let flags = flag::UNICODE | flag::NTLM | flag::KEY_EXCH | flag::N128 | flag::EXTENDED_SESSIONSECURITY;
        let msg = authenticate(flags, "User", "Domain", &nt, &sealed, [0; 16]);
        let auth = read_authenticate(&msg).unwrap();
        assert_eq!((auth.user.as_str(), auth.domain.as_str(), auth.workstation.as_str(), auth.mic), ("User", "Domain", "WS", None));
        let sc: [u8; 8] = unhex("0123456789abcdef").try_into().unwrap();
        assert_eq!(check(&auth, &msg, &nt_hash("Password"), &sc, &[], &[]), Ok([0x55; 16]));
        // without key exchange the key is SessionBaseKey itself
        let plain = read_authenticate(&authenticate(flags & !flag::KEY_EXCH, "User", "Domain", &nt, &[], [0; 16])).unwrap();
        assert_eq!(hex(&check(&plain, &msg, &nt_hash("Password"), &sc, &[], &[]).unwrap()), "8de40ccadbc14a82f15cb0ad0de95ca3");
        // the name's case does not matter (it is put in capitals); the domain's does
        let lower = read_authenticate(&authenticate(flags, "user", "Domain", &nt, &sealed, [0; 16])).unwrap();
        assert!(check(&lower, &msg, &nt_hash("Password"), &sc, &[], &[]).is_ok());
    }

    #[test]
    fn what_is_refused() {
        let sc: [u8; 8] = unhex("0123456789abcdef").try_into().unwrap();
        let nt = example_nt(&[]);
        let f = flag::UNICODE | flag::NTLM;
        let read = |m: &[u8]| read_authenticate(m).unwrap();
        let m = authenticate(f, "User", "Domain", &nt, &[], [0; 16]);
        assert_eq!(check(&read(&m), &m, &nt_hash("password"), &sc, &[], &[]), Err(Refused::WrongPassword));
        assert_eq!(check(&read(&m), &m, &nt_hash("Password"), &[0; 8], &[], &[]), Err(Refused::WrongPassword), "another challenge: a replay");
        let m = authenticate(f, "User", "Domain", &[7; 24], &[], [0; 16]);
        assert_eq!(check(&read(&m), &m, &nt_hash("Password"), &sc, &[], &[]), Err(Refused::NotV2));
        let m = authenticate(f | flag::ANONYMOUS, "", "", &[], &[], [0; 16]);
        assert_eq!(check(&read(&m), &m, &nt_hash("Password"), &sc, &[], &[]), Err(Refused::Anonymous));
        // broken messages: cut, a field past the end, another message type
        let good = authenticate(f, "User", "Domain", &nt, &[], [0; 16]);
        assert_eq!(read_authenticate(&good[..good.len() - 1]), None);
        let mut far = good.clone();
        far[24..28].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
        assert_eq!(read_authenticate(&far), None);
        assert_eq!(read_authenticate(&challenge(0, [0; 8], "x", 0)), None);
    }

    #[test]
    fn the_mic_covers_all_three_messages() {
        let sc: [u8; 8] = unhex("0123456789abcdef").try_into().unwrap();
        // MsvAvFlags 0x2: the client says a MIC is there
        let nt = example_nt(&[6, 0, 4, 0, 2, 0, 0, 0]);
        let neg = [&SIGNATURE[..], &1u32.to_le_bytes(), &(flag::UNICODE | flag::KEY_EXCH).to_le_bytes()].concat();
        let ch = challenge(read_negotiate(&neg).unwrap(), sc, "phai-server", 0);
        // the random key 55×16 sealed under this response's own SessionBaseKey (its AV pairs
        // differ from 4.2.4's, so its proof and base key do too)
        let base = hmac_md5(&ntowfv2(&nt_hash("Password"), "User", "Domain"), &nt[..16]);
        let sealed = rc4(&base, &[0x55; 16]);
        let flags = flag::UNICODE | flag::NTLM | flag::KEY_EXCH;
        let blank = authenticate(flags, "User", "Domain", &nt, &sealed, [0; 16]);
        let mic: [u8; 16] = hmac_md5(&[0x55; 16], &[&neg[..], &ch, &blank].concat());
        let msg = authenticate(flags, "User", "Domain", &nt, &sealed, mic);
        let auth = read_authenticate(&msg).unwrap();
        assert_eq!(auth.mic, Some(mic));
        assert_eq!(check(&auth, &msg, &nt_hash("Password"), &sc, &neg, &ch), Ok([0x55; 16]));
        // the server's challenge changed on the way (its flags, say): the MIC catches it
        let mut ch2 = ch.clone();
        ch2[20] ^= 0x10;
        assert_eq!(check(&auth, &msg, &nt_hash("Password"), &sc, &neg, &ch2), Err(Refused::BadMic));
    }

    #[test]
    fn gss_mic_against_python() {
        // the same definition worked out in Python's hashlib/hmac (with its own RC4)
        let f = flag::N128 | flag::KEY_EXCH;
        assert_eq!(hex(&gss_mic(&[0x55; 16], f, false, 0, b"abc")), "0100000084ad74aa907a9fa900000000");
        assert_eq!(hex(&gss_mic(&[0x55; 16], f, true, 0, b"abc")), "01000000adeeda967533930000000000");
        assert_ne!(gss_mic(&[0x55; 16], f, true, 1, b"abc"), gss_mic(&[0x55; 16], f, true, 0, b"abc"));
    }

    #[test]
    fn the_challenge_s_layout() {
        let c = challenge(flag::UNICODE | flag::SIGN | flag::KEY_EXCH | flag::VERSION, [9; 8], "phai-server", 0x01d0_0000_0000_0000);
        assert_eq!(&c[..12], b"NTLMSSP\0\x02\0\0\0");
        let f = u32_at(&c, 20).unwrap();
        assert_eq!(f & (flag::SIGN | flag::KEY_EXCH | flag::TARGET_INFO | flag::UNICODE), flag::SIGN | flag::KEY_EXCH | flag::TARGET_INFO | flag::UNICODE);
        assert_eq!(f & flag::SEAL, 0, "not asked for, not given");
        assert_eq!(&c[24..32], &[9; 8]);
        assert_eq!(text(field(&c, 12).unwrap(), true), "PHAI-SERVER");
        let info = field(&c, 40).unwrap();
        assert_eq!(u16_at(info, 0), Some(av::NB_DOMAIN));
        assert!(info.ends_with(&[0, 0, 0, 0]), "the AV pairs end with MsvAvEOL");
        // a name longer than NetBIOS's 15 letters is cut
        let long = challenge(0, [0; 8], "a-very-long-server-name", 0);
        assert_eq!(text(field(&long, 12).unwrap(), true), "A-VERY-LONG-SER");
    }
}
