//! SMB2 on TCP: each message framed by four bytes (MS-SMB2 2.1: a zero, then the length in
//! three bytes, big-endian), the 64-byte header (2.2.1), commands (2.2.1.2) and status codes
//! (MS-ERREF 2.3.1).

/// The largest message taken: an 8 MiB write (the most this server offers, `MAX_IO`) with its
/// header and request, and some room. A frame saying more is a broken or hostile client, and the
/// connection ends before anything is read into memory.
pub const MAX_MESSAGE: usize = MAX_IO as usize + 64 * 1024;

/// The most one READ, WRITE or IOCTL carries (MaxReadSize and MaxWriteSize offered with
/// SMB2_GLOBAL_CAP_LARGE_MTU; 2.0.2 without it gets 64 KiB).
pub const MAX_IO: u32 = 8 * 1024 * 1024;

/// The header's first four bytes: 0xFE 'S' 'M' 'B'.
pub const PROTOCOL: [u8; 4] = [0xfe, b'S', b'M', b'B'];
/// An SMB1 message's (MS-CIFS 2.2.3.1): only its NEGOTIATE is answered, to move up to SMB2.
pub const PROTOCOL1: [u8; 4] = [0xff, b'S', b'M', b'B'];
/// An encrypted message's (2.2.41, SMB2 TRANSFORM_HEADER).
pub const PROTOCOL_TRANSFORM: [u8; 4] = [0xfd, b'S', b'M', b'B'];

pub const HEADER: usize = 64;

/// The commands (2.2.1.2).
pub mod cmd {
    pub const NEGOTIATE: u16 = 0x00;
    pub const SESSION_SETUP: u16 = 0x01;
    pub const LOGOFF: u16 = 0x02;
    pub const TREE_CONNECT: u16 = 0x03;
    pub const TREE_DISCONNECT: u16 = 0x04;
    pub const CREATE: u16 = 0x05;
    pub const CLOSE: u16 = 0x06;
    pub const FLUSH: u16 = 0x07;
    pub const READ: u16 = 0x08;
    pub const WRITE: u16 = 0x09;
    pub const LOCK: u16 = 0x0a;
    pub const IOCTL: u16 = 0x0b;
    pub const CANCEL: u16 = 0x0c;
    pub const ECHO: u16 = 0x0d;
    pub const QUERY_DIRECTORY: u16 = 0x0e;
    pub const CHANGE_NOTIFY: u16 = 0x0f;
    pub const QUERY_INFO: u16 = 0x10;
    pub const SET_INFO: u16 = 0x11;
    pub const OPLOCK_BREAK: u16 = 0x12;
}

/// The header's flags (2.2.1.1).
pub mod flags {
    pub const SERVER_TO_REDIR: u32 = 0x0000_0001;
    pub const ASYNC_COMMAND: u32 = 0x0000_0002;
    pub const RELATED_OPERATIONS: u32 = 0x0000_0004;
    pub const SIGNED: u32 = 0x0000_0008;
    pub const PRIORITY_MASK: u32 = 0x0000_0070;
    pub const DFS_OPERATIONS: u32 = 0x1000_0000;
    pub const REPLAY_OPERATION: u32 = 0x2000_0000;
}

/// NTSTATUS codes the server answers with (MS-ERREF 2.3.1).
pub mod status {
    pub const SUCCESS: u32 = 0x0000_0000;
    pub const PENDING: u32 = 0x0000_0103;
    pub const BUFFER_OVERFLOW: u32 = 0x8000_0005;
    pub const NO_MORE_FILES: u32 = 0x8000_0006;
    pub const INFO_LENGTH_MISMATCH: u32 = 0xc000_0004;
    pub const INVALID_HANDLE: u32 = 0xc000_0008;
    pub const INVALID_PARAMETER: u32 = 0xc000_000d;
    pub const INVALID_DEVICE_REQUEST: u32 = 0xc000_0010;
    pub const END_OF_FILE: u32 = 0xc000_0011;
    pub const MORE_PROCESSING_REQUIRED: u32 = 0xc000_0016;
    pub const ACCESS_DENIED: u32 = 0xc000_0022;
    pub const BUFFER_TOO_SMALL: u32 = 0xc000_0023;
    pub const OBJECT_NAME_INVALID: u32 = 0xc000_0033;
    pub const OBJECT_NAME_NOT_FOUND: u32 = 0xc000_0034;
    pub const OBJECT_NAME_COLLISION: u32 = 0xc000_0035;
    pub const OBJECT_PATH_NOT_FOUND: u32 = 0xc000_003a;
    pub const SHARING_VIOLATION: u32 = 0xc000_0043;
    pub const LOGON_FAILURE: u32 = 0xc000_006d;
    pub const ACCOUNT_LOCKED_OUT: u32 = 0xc000_0234;
    pub const DISK_FULL: u32 = 0xc000_007f;
    pub const INSUFFICIENT_RESOURCES: u32 = 0xc000_009a;
    pub const FILE_IS_A_DIRECTORY: u32 = 0xc000_00ba;
    pub const NOT_SUPPORTED: u32 = 0xc000_00bb;
    pub const NETWORK_NAME_DELETED: u32 = 0xc000_00c9;
    pub const BAD_NETWORK_NAME: u32 = 0xc000_00cc;
    pub const REQUEST_NOT_ACCEPTED: u32 = 0xc000_00d0;
    pub const DIRECTORY_NOT_EMPTY: u32 = 0xc000_0101;
    pub const NOT_A_DIRECTORY: u32 = 0xc000_0103;
    pub const CANCELLED: u32 = 0xc000_0120;
    pub const FILE_CLOSED: u32 = 0xc000_0128;
    pub const USER_SESSION_DELETED: u32 = 0xc000_0203;
    pub const NETWORK_SESSION_EXPIRED: u32 = 0xc000_035c;
}

/// Why a frame is refused; the connection ends (MS-SMB2 3.3.5.2: a message that cannot be read
/// "MUST disconnect").
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The first byte is not zero (a NetBIOS session message other than "session message").
    NotASessionMessage,
    /// No message at all.
    Empty,
    /// Longer than `MAX_MESSAGE`.
    TooLong(usize),
}

/// The length of the message whose four framing bytes are `head` (2.1).
pub fn frame_len(head: [u8; 4]) -> Result<usize, Refused> {
    if head[0] != 0 {
        return Err(Refused::NotASessionMessage);
    }
    let n = (head[1] as usize) << 16 | (head[2] as usize) << 8 | head[3] as usize;
    match n {
        0 => Err(Refused::Empty),
        n if n > MAX_MESSAGE => Err(Refused::TooLong(n)),
        n => Ok(n),
    }
}

/// `msg` framed for TCP.
pub fn frame(msg: &[u8]) -> Vec<u8> {
    let n = msg.len();
    assert!(n < 1 << 24, "an SMB message is under 16 MiB");
    let mut out = Vec::with_capacity(n + 4);
    out.extend_from_slice(&[0, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
    out.extend_from_slice(msg);
    out
}

pub fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

pub fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

/// The SMB2 header (2.2.1.1 sync, 2.2.1.2 async).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    pub credit_charge: u16,
    /// In a response the status; in a request (3.x) the channel sequence in its low 16 bits.
    pub status: u32,
    pub command: u16,
    /// Credits asked for (request) or granted (response).
    pub credits: u16,
    pub flags: u32,
    /// Where the next message of a compound starts, from this header; 0 for the last.
    pub next_command: u32,
    pub message_id: u64,
    /// With ASYNC_COMMAND: the async id; else the sync form's reserved word and tree id.
    pub async_id: u64,
    pub tree_id: u32,
    pub session_id: u64,
    pub signature: [u8; 16],
}

impl Header {
    /// The header at the start of `msg`, or None when it is not one (too short, another
    /// protocol, the wrong structure size).
    pub fn parse(msg: &[u8]) -> Option<Header> {
        if msg.len() < HEADER || msg[..4] != PROTOCOL || u16_at(msg, 4)? != 64 {
            return None;
        }
        let flags = u32_at(msg, 16)?;
        let async_ = flags & flags::ASYNC_COMMAND != 0;
        Some(Header {
            credit_charge: u16_at(msg, 6)?,
            status: u32_at(msg, 8)?,
            command: u16_at(msg, 12)?,
            credits: u16_at(msg, 14)?,
            flags,
            next_command: u32_at(msg, 20)?,
            message_id: u64_at(msg, 24)?,
            async_id: if async_ { u64_at(msg, 32)? } else { 0 },
            tree_id: if async_ { 0 } else { u32_at(msg, 36)? },
            session_id: u64_at(msg, 40)?,
            signature: msg[48..64].try_into().ok()?,
        })
    }

    /// The 64 bytes of this header.
    pub fn write(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[..4].copy_from_slice(&PROTOCOL);
        b[4..6].copy_from_slice(&64u16.to_le_bytes());
        b[6..8].copy_from_slice(&self.credit_charge.to_le_bytes());
        b[8..12].copy_from_slice(&self.status.to_le_bytes());
        b[12..14].copy_from_slice(&self.command.to_le_bytes());
        b[14..16].copy_from_slice(&self.credits.to_le_bytes());
        b[16..20].copy_from_slice(&self.flags.to_le_bytes());
        b[20..24].copy_from_slice(&self.next_command.to_le_bytes());
        b[24..32].copy_from_slice(&self.message_id.to_le_bytes());
        if self.flags & flags::ASYNC_COMMAND != 0 {
            b[32..40].copy_from_slice(&self.async_id.to_le_bytes());
        } else {
            b[36..40].copy_from_slice(&self.tree_id.to_le_bytes());
        }
        b[40..48].copy_from_slice(&self.session_id.to_le_bytes());
        b[48..64].copy_from_slice(&self.signature);
        b
    }

    /// The header of the answer to this request: the same command, message id, tree and
    /// session, from the server, with `status`, and `credits` granted.
    pub fn answer(&self, status: u32, credits: u16) -> Header {
        Header {
            credit_charge: self.credit_charge,
            status,
            command: self.command,
            credits,
            flags: flags::SERVER_TO_REDIR | (self.flags & (flags::ASYNC_COMMAND | flags::RELATED_OPERATIONS | flags::PRIORITY_MASK)),
            next_command: 0,
            message_id: self.message_id,
            async_id: self.async_id,
            tree_id: self.tree_id,
            session_id: self.session_id,
            signature: [0; 16],
        }
    }
}

/// An error response's body (2.2.2): StructureSize 9, no error contexts, and the one byte of
/// ErrorData the structure size counts.
pub fn error_body() -> [u8; 9] {
    [9, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// A whole message: `header` and `body`.
pub fn message(header: &Header, body: &[u8]) -> Vec<u8> {
    let mut m = header.write().to_vec();
    m.extend_from_slice(body);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        assert_eq!(frame(&[1, 2, 3]), vec![0, 0, 0, 3, 1, 2, 3]);
        assert_eq!(frame_len([0, 0, 1, 0]), Ok(256));
        assert_eq!(frame_len([0, 0x80, 0, 0]), Ok(0x80_0000));
        assert_eq!(frame_len([0x85, 0, 0, 0]), Err(Refused::NotASessionMessage), "NetBIOS keep-alive or session request");
        assert_eq!(frame_len([0, 0, 0, 0]), Err(Refused::Empty));
        assert_eq!(frame_len([0, 0xff, 0xff, 0xff]), Err(Refused::TooLong(0xff_ffff)), "16 MiB is refused before it is read");
    }

    #[test]
    fn a_header_both_ways() {
        let h = Header { credit_charge: 1, command: cmd::CREATE, credits: 31, flags: flags::SIGNED, message_id: 7, tree_id: 5, session_id: 0x1122_3344_5566_7788, signature: [9; 16], ..Header::default() };
        let b = h.write();
        // the layout of 2.2.1.2, byte by byte where it matters
        assert_eq!(&b[..8], &[0xfe, b'S', b'M', b'B', 64, 0, 1, 0]);
        assert_eq!(&b[12..16], &[5, 0, 31, 0]);
        assert_eq!(&b[24..32], &7u64.to_le_bytes());
        assert_eq!(&b[36..40], &5u32.to_le_bytes());
        assert_eq!(Header::parse(&b), Some(h.clone()));
        // async: the async id where the sync form has its reserved word and tree id
        let a = Header { flags: flags::ASYNC_COMMAND, async_id: 0xabcd, ..h };
        let b = a.write();
        assert_eq!(&b[32..40], &0xabcdu64.to_le_bytes());
        assert_eq!(Header::parse(&b).unwrap().async_id, 0xabcd);
        // not a header
        assert_eq!(Header::parse(&b[..63]), None);
        let mut smb1 = b;
        smb1[0] = 0xff;
        assert_eq!(Header::parse(&smb1), None);
    }

    #[test]
    fn an_answer_keeps_the_request_s_ids() {
        let req = Header { command: cmd::READ, credits: 8, flags: flags::RELATED_OPERATIONS | flags::SIGNED, message_id: 41, tree_id: 3, session_id: 9, ..Header::default() };
        let a = req.answer(status::END_OF_FILE, 8);
        assert_eq!((a.command, a.message_id, a.tree_id, a.session_id, a.status), (cmd::READ, 41, 3, 9, status::END_OF_FILE));
        assert_eq!(a.flags, flags::SERVER_TO_REDIR | flags::RELATED_OPERATIONS, "signing is set when the answer is signed, not copied");
    }
}
