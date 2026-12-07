//! The little of ASN.1 DER (ITU-T X.690) that SPNEGO needs, and SPNEGO's tokens (RFC 4178,
//! MS-SPNG): how an SMB client and server agree to sign in with NTLM. Only one-byte tags and
//! definite lengths are read, as DER allows; anything else is refused, never guessed.

/// The OID of SPNEGO, 1.3.6.1.5.5.2 (RFC 4178 4.1), as DER content.
pub const OID_SPNEGO: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x02];
/// The OID of NTLM, 1.3.6.1.4.1.311.2.2.10 (MS-NLMP 1.9).
pub const OID_NTLMSSP: &[u8] = &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x02, 0x0a];

/// One element at the start of `b`: its tag, its content and what follows it.
pub fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, b) = b.split_first()?;
    if tag & 0x1f == 0x1f {
        return None; // a tag of several bytes: SPNEGO has none
    }
    let (&first, b) = b.split_first()?;
    let (len, b) = if first < 0x80 {
        (first as usize, b)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || b.len() < n {
            return None; // indefinite (BER, not DER) or absurd
        }
        (b[..n].iter().fold(0usize, |a, &x| a << 8 | x as usize), &b[n..])
    };
    if len > b.len() {
        return None;
    }
    Some((tag, &b[..len], &b[len..]))
}

/// An element: `tag` around `content`, its length in DER's shortest form.
pub fn put(tag: u8, content: &[u8]) -> Vec<u8> {
    let n = content.len();
    let mut out = vec![tag];
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = n.to_be_bytes().into_iter().skip_while(|&x| x == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(content);
    out
}

/// The token the server puts in its NEGOTIATE response (MS-SMB2 3.3.5.4, MS-SPNG 3.2.5.2):
/// GSS-API's initial token holding a NegTokenInit that offers NTLM only. No Kerberos: a Phai
/// Server is no domain member (docs/smb.md).
pub fn server_init() -> Vec<u8> {
    let mechs = put(0x30, &put(0x06, OID_NTLMSSP));
    let init = put(0x30, &put(0xa0, &mechs));
    let mut inner = put(0x06, OID_SPNEGO);
    inner.extend_from_slice(&put(0xa0, &init));
    put(0x60, &inner)
}

/// What a client's SESSION_SETUP security buffer holds.
#[derive(Debug, PartialEq, Eq)]
pub enum Token<'a> {
    /// The first: the mechanisms it offers (OIDs as DER content) and maybe the first token of
    /// the one it prefers.
    /// `mech_list` is the MechTypeList as sent (its DER), which the mechListMIC covers.
    Init { mechs: Vec<&'a [u8]>, mech_list: &'a [u8], token: Option<&'a [u8]>, mic: Option<&'a [u8]> },
    /// A later one: the next token, and the MIC over the mechanism list.
    Resp { state: Option<u8>, token: Option<&'a [u8]>, mic: Option<&'a [u8]> },
    /// NTLM's own message without SPNEGO around it ("NTLMSSP\0..."), as some clients send.
    Raw(&'a [u8]),
}

/// The fields of a NegTokenInit or NegTokenResp, by their context tags [0] to [3].
fn fields(seq: &[u8]) -> Option<[Option<&[u8]>; 4]> {
    let mut f = [None; 4];
    let mut rest = seq;
    while !rest.is_empty() {
        let (tag, content, more) = tlv(rest)?;
        if (0xa0..=0xa3).contains(&tag) {
            f[(tag - 0xa0) as usize] = Some(content);
        }
        rest = more;
    }
    Some(f)
}

/// The OCTET STRING inside a field.
fn octets(field: Option<&[u8]>) -> Option<Option<&[u8]>> {
    match field {
        None => Some(None),
        Some(f) => match tlv(f)? {
            (0x04, c, _) => Some(Some(c)),
            _ => None,
        },
    }
}

/// A client's security buffer read; None when it is none of SPNEGO's forms.
pub fn parse_client(b: &[u8]) -> Option<Token<'_>> {
    if b.starts_with(b"NTLMSSP\0") {
        return Some(Token::Raw(b));
    }
    let (tag, content, _) = tlv(b)?;
    match tag {
        // [APPLICATION 0]: the OID of SPNEGO, then [0] NegTokenInit
        0x60 => {
            let (t, oid, rest) = tlv(content)?;
            if t != 0x06 || oid != OID_SPNEGO {
                return None;
            }
            let (t, init, _) = tlv(rest)?;
            if t != 0xa0 {
                return None;
            }
            let (t, seq, _) = tlv(init)?;
            if t != 0x30 {
                return None;
            }
            let f = fields(seq)?;
            let mut mechs = Vec::new();
            if let Some(list) = f[0] {
                let (t, mut l, _) = tlv(list)?;
                if t != 0x30 {
                    return None;
                }
                while !l.is_empty() {
                    let (t, oid, more) = tlv(l)?;
                    if t != 0x06 {
                        return None;
                    }
                    mechs.push(oid);
                    l = more;
                }
            }
            Some(Token::Init { mechs, mech_list: f[0].unwrap_or(&[]), token: octets(f[2])?, mic: octets(f[3])? })
        }
        // [1] NegTokenResp
        0xa1 => {
            let (t, seq, _) = tlv(content)?;
            if t != 0x30 {
                return None;
            }
            let f = fields(seq)?;
            let state = match f[0] {
                None => None,
                Some(e) => match tlv(e)? {
                    (0x0a, [s], _) => Some(*s),
                    _ => return None,
                },
            };
            Some(Token::Resp { state, token: octets(f[2])?, mic: octets(f[3])? })
        }
        _ => None,
    }
}

/// NegTokenResp's states (RFC 4178 4.2.2).
pub mod state {
    pub const ACCEPT_COMPLETED: u8 = 0;
    pub const ACCEPT_INCOMPLETE: u8 = 1;
    pub const REJECT: u8 = 2;
}

/// The server's NegTokenResp: its state, NTLM named as the mechanism on the first answer, its
/// token (NTLM's CHALLENGE) and its MIC.
pub fn server_resp(state: u8, first: bool, token: Option<&[u8]>, mic: Option<&[u8]>) -> Vec<u8> {
    let mut seq = put(0xa0, &put(0x0a, &[state]));
    if first {
        seq.extend_from_slice(&put(0xa1, &put(0x06, OID_NTLMSSP)));
    }
    if let Some(t) = token {
        seq.extend_from_slice(&put(0xa2, &put(0x04, t)));
    }
    if let Some(m) = mic {
        seq.extend_from_slice(&put(0xa3, &put(0x04, m)));
    }
    put(0xa1, &put(0x30, &seq))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_in_der_s_shortest_form() {
        assert_eq!(put(0x04, &[1, 2]), vec![0x04, 2, 1, 2]);
        let long = put(0x04, &[0; 200]);
        assert_eq!(&long[..3], &[0x04, 0x81, 200]);
        let longer = put(0x04, &[0; 300]);
        assert_eq!(&longer[..4], &[0x04, 0x82, 0x01, 0x2c]);
        let (t, c, rest) = tlv(&longer).unwrap();
        assert_eq!((t, c.len(), rest.len()), (0x04, 300, 0));
        // refused: indefinite length, a length past the end, a long tag, nothing
        assert_eq!(tlv(&[0x30, 0x80, 0, 0]), None);
        assert_eq!(tlv(&[0x04, 5, 1, 2]), None);
        assert_eq!(tlv(&[0x1f, 1, 0]), None);
        assert_eq!(tlv(&[0x04, 0x85, 1, 1, 1, 1, 1]), None);
        assert_eq!(tlv(&[]), None);
    }

    #[test]
    fn the_server_s_offer() {
        // 60 1c | 06 06 <spnego> | a0 12 | 30 10 | a0 0e | 30 0c | 06 0a <ntlm>: the bytes worked
        // out from RFC 4178 4.2.1 by hand
        let t = server_init();
        let want: Vec<u8> = [&[0x60, 0x1c, 0x06, 0x06][..], OID_SPNEGO, &[0xa0, 0x12, 0x30, 0x10, 0xa0, 0x0e, 0x30, 0x0c, 0x06, 0x0a], OID_NTLMSSP].concat();
        assert_eq!(t, want);
        // and read back as a client would
        let mech_list = put(0x30, &put(0x06, OID_NTLMSSP));
        assert_eq!(parse_client(&t), Some(Token::Init { mechs: vec![OID_NTLMSSP], mech_list: &mech_list, token: None, mic: None }));
    }

    #[test]
    fn a_client_s_tokens() {
        // NegTokenInit with NTLM and an NTLM NEGOTIATE inside, as Windows sends first
        let ntlm = b"NTLMSSP\0\x01\0\0\0".to_vec();
        let mechs = put(0x30, &[put(0x06, OID_NTLMSSP), put(0x06, &[0x2a, 0x86, 0x48])].concat());
        let seq = put(0x30, &[put(0xa0, &mechs), put(0xa2, &put(0x04, &ntlm))].concat());
        let init = put(0x60, &[put(0x06, OID_SPNEGO), put(0xa0, &seq)].concat());
        assert_eq!(parse_client(&init), Some(Token::Init { mechs: vec![OID_NTLMSSP, &[0x2a, 0x86, 0x48]], mech_list: &mechs, token: Some(&ntlm[..]), mic: None }));
        // NegTokenResp with NTLM's AUTHENTICATE and a MIC
        let resp = put(0xa1, &put(0x30, &[put(0xa2, &put(0x04, b"NTLMSSP\0\x03")), put(0xa3, &put(0x04, &[7; 16]))].concat()));
        assert_eq!(parse_client(&resp), Some(Token::Resp { state: None, token: Some(&b"NTLMSSP\0\x03"[..]), mic: Some(&[7u8; 16][..]) }));
        // raw NTLM
        assert_eq!(parse_client(b"NTLMSSP\0\x01"), Some(Token::Raw(b"NTLMSSP\0\x01")));
        // the server's own answer reads back
        let s = server_resp(state::ACCEPT_INCOMPLETE, true, Some(b"NTLMSSP\0\x02"), None);
        assert_eq!(parse_client(&s), Some(Token::Resp { state: Some(1), token: Some(&b"NTLMSSP\0\x02"[..]), mic: None }));
        // broken: another GSS mechanism's OID, a cut token, a field that is not an OCTET STRING
        let krb = put(0x60, &[put(0x06, &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02]), put(0xa0, &seq)].concat());
        assert_eq!(parse_client(&krb), None);
        assert_eq!(parse_client(&init[..init.len() - 3]), None);
        let bad = put(0xa1, &put(0x30, &put(0xa2, &put(0x02, &[1]))));
        assert_eq!(parse_client(&bad), None);
    }
}
