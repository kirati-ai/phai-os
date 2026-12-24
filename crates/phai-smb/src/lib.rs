//! `phai-smb`: Phai's file sharing, so Windows, macOS and Linux machines open the Server's
//! shared folders. SMB 2 and 3 written from Microsoft's open specifications, never from Samba's
//! code (GPL) or anyone else's (the owner, 2026-12-07: "Phai's own SMB"; blueprint 7.1 decision 48;
//! the plan, phase by phase: docs/smb.md).
//!
//! - [`wire`]: messages on TCP port 445 (MS-SMB2 2.1), the SMB2 header (2.2.1), commands,
//!   NTSTATUS codes (MS-ERREF 2.3), the error response (2.2.2).
//! - [`negotiate`]: NEGOTIATE (2.2.3, 2.2.4, 3.3.5.4): the dialect (2.0.2 to 3.1.1), signing
//!   always required, the 3.1.1 contexts (SHA-512 pre-authentication integrity, the cipher, the
//!   signing algorithm), and an old client's SMB1 negotiate moved up to SMB2 (3.3.5.3).
//! - [`der`]: the little of ASN.1 DER that SPNEGO needs (X.690), and the SPNEGO token the server
//!   offers (RFC 4178, MS-SPNG): NTLM.
//! - [`watch`]: folders watched for CHANGE_NOTIFY (the kernel's inotify), and the changes laid
//!   out as FILE_NOTIFY_INFORMATION (MS-FSCC 2.7.1).
//!
//! What is still to come (sign-in with NTLMv2, files, the share list, encryption, the service)
//! is in docs/smb.md, in order.

pub mod der;
pub mod negotiate;
pub mod conn;
pub mod lock;
pub mod ntlm;
pub mod rpc;
pub mod seal;
pub mod share;
pub mod sign;
pub mod tries;
pub mod watch;
pub mod wire;
pub mod wsd;

/// Windows' time: 100-nanosecond steps since 1601-01-01 (MS-DTYP 2.3.3).
pub fn filetime(unix_secs: u64, nanos: u32) -> u64 {
    (unix_secs + 11_644_473_600) * 10_000_000 + u64::from(nanos / 100)
}

/// Now, as Windows counts time.
pub fn filetime_now() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    filetime(d.as_secs(), d.subsec_nanos())
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_time() {
        // 1970-01-01 is 116444736000000000 in Windows' count (MS-DTYP 2.3.3)
        assert_eq!(super::filetime(0, 0), 116_444_736_000_000_000);
        assert_eq!(super::filetime(1, 500), 116_444_736_010_000_005);
    }
}
