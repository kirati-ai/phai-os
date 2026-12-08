//! The share list (docs/smb.md ส4): the `srvsvc` named pipe on IPC$, DCE/RPC's connection-oriented
//! PDUs (C706 chapter 12, [MS-RPCE] 2.2.2) carrying NDR 2.0 (C706 chapter 14) and the three calls of
//! [MS-SRVS] a client asks to list and look at shares: NetrShareEnum (opnum 15), NetrShareGetInfo
//! (16) and NetrServerGetInfo (21). Bytes in, bytes out: no socket and no session here, so all of it
//! is tested on any machine. What a person sees is decided by the caller ([`Host`]): only the
//! shares they may open, and IPC$.

use std::collections::VecDeque;

/// PDU types (C706 12.6.4).
mod ptype {
    pub const REQUEST: u8 = 0;
    pub const RESPONSE: u8 = 2;
    pub const FAULT: u8 = 3;
    pub const BIND: u8 = 11;
    pub const BIND_ACK: u8 = 12;
    pub const BIND_NAK: u8 = 13;
    pub const ALTER_CONTEXT: u8 = 14;
    pub const ALTER_CONTEXT_RESP: u8 = 15;
}

const FIRST_FRAG: u8 = 0x01;
const LAST_FRAG: u8 = 0x02;
const OBJECT_UUID: u8 = 0x80;

/// Fault statuses (C706 appendix E, [MS-RPCE] 2.2.2.11).
pub mod fault {
    pub const OP_RNG_ERROR: u32 = 0x1c01_0002;
    pub const UNK_IF: u32 = 0x1c01_0003;
    pub const PROTO_ERROR: u32 = 0x1c01_000b;
    pub const ACCESS_DENIED: u32 = 5;
}

/// What the answers come from: the machine's name and comment, and the shares this person may
/// open (IPC$ is added here).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Host {
    pub name: String,
    pub comment: String,
    pub shares: Vec<ShareEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareEntry {
    pub name: String,
    /// STYPE_DISKTREE 0; IPC$ is STYPE_IPC | STYPE_SPECIAL ([MS-SRVS] 2.2.2.4).
    pub kind: u32,
    pub remark: String,
}

pub const STYPE_DISKTREE: u32 = 0;
pub const STYPE_IPC_SPECIAL: u32 = 0x8000_0003;

/// Win32 errors the calls answer ([MS-ERREF] 2.2, [MS-SRVS] 3.1.4).
pub mod werr {
    pub const ACCESS_DENIED: u32 = 5;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const INVALID_LEVEL: u32 = 124;
    pub const NET_NAME_NOT_FOUND: u32 = 2310;
}

/// An interface's or transfer syntax's id: a UUID as carried (its first three fields little-endian)
/// and a version (major in the low half).
type Syntax = ([u8; 16], u32);

/// srvsvc 4b324fc8-1670-01d3-1278-5a47bf6ee188 version 3.0 ([MS-SRVS] 1.9).
const SRVSVC: Syntax = ([0xc8, 0x4f, 0x32, 0x4b, 0x70, 0x16, 0xd3, 0x01, 0x12, 0x78, 0x5a, 0x47, 0xbf, 0x6e, 0xe1, 0x88], 3);
/// NDR 2.0, 8a885d04-1ceb-11c9-9fe8-08002b104860 version 2 (C706 14.1).
const NDR: Syntax = ([0x04, 0x5d, 0x88, 0x8a, 0xeb, 0x1c, 0xc9, 0x11, 0x9f, 0xe8, 0x08, 0x00, 0x2b, 0x10, 0x48, 0x60], 2);
/// Bind-time feature negotiation's first eight bytes, 6cb71c2c-9812-4540 ([MS-RPCE] 3.3.1.5.3).
const BIND_TIME: [u8; 8] = [0x2c, 0x1c, 0xb7, 0x6c, 0x12, 0x98, 0x40, 0x45];

/// The pipe's name told in bind_ack ([MS-SRVS] 2.1).
const SEC_ADDR: &[u8] = b"\\PIPE\\srvsvc\0";

/// Bytes waiting to become a PDU, a request's stub across fragments, answers waiting to be read,
/// at most.
const MAX_INPUT: usize = 64 * 1024;
const MAX_STUB: usize = 64 * 1024;
const MAX_OUT: usize = 64;
/// Shares listed at most (a directory with more is broken or hostile).
const MAX_SHARES: usize = 4096;

/// One open of the `srvsvc` pipe.
#[derive(Debug, Default)]
pub struct Pipe {
    /// Presentation contexts bound to srvsvc over NDR.
    contexts: Vec<u16>,
    /// The longest fragment the client takes (its max_recv_frag).
    max_frag: usize,
    input: Vec<u8>,
    /// A request coming in fragments: its call, context, opnum and stub so far.
    partial: Option<(u32, u16, u16, Vec<u8>)>,
    /// PDUs waiting to be read, each a message; the front may be part read.
    out: VecDeque<Vec<u8>>,
}

impl Pipe {
    pub fn new() -> Pipe {
        Pipe { max_frag: 4280, ..Pipe::default() }
    }

    /// Bytes written to the pipe (WRITE, or IOCTL's transceive): every whole PDU in them is
    /// answered, its answers queued for [`Pipe::read`]. Err: the input cannot be PDUs (the client
    /// is told the pipe is broken).
    pub fn write(&mut self, data: &[u8], host: &Host) -> Result<(), ()> {
        if self.input.len() + data.len() > MAX_INPUT {
            self.input.clear();
            return Err(());
        }
        self.input.extend_from_slice(data);
        loop {
            if self.input.len() < 16 {
                return Ok(());
            }
            let h = &self.input;
            if h[0] != 5 || h[1] != 0 || h[4] & 0xf0 != 0x10 {
                // not version 5.0 or not little-endian: nothing after it can be trusted
                self.input.clear();
                return Err(());
            }
            let frag = u16::from_le_bytes([h[8], h[9]]) as usize;
            if frag < 16 {
                self.input.clear();
                return Err(());
            }
            if self.input.len() < frag {
                return Ok(());
            }
            let pdu: Vec<u8> = self.input.drain(..frag).collect();
            self.pdu(&pdu, host);
        }
    }

    /// The next message to read, at most `max` bytes, and whether more of it is left
    /// (STATUS_BUFFER_OVERFLOW). None: nothing waiting.
    pub fn read(&mut self, max: usize) -> Option<(Vec<u8>, bool)> {
        let front = self.out.front_mut()?;
        if front.len() <= max {
            return self.out.pop_front().map(|m| (m, false));
        }
        let rest = front.split_off(max);
        let part = std::mem::replace(front, rest);
        Some((part, true))
    }

    /// Answers waiting.
    pub fn waiting(&self) -> usize {
        self.out.len()
    }

    fn send(&mut self, pdu: Vec<u8>) {
        if self.out.len() < MAX_OUT {
            self.out.push_back(pdu);
        }
    }

    fn pdu(&mut self, p: &[u8], host: &Host) {
        let (kind, flags, call) = (p[2], p[3], u32::from_le_bytes([p[12], p[13], p[14], p[15]]));
        let auth = u16::from_le_bytes([p[10], p[11]]) as usize;
        let body = &p[16..p.len() - if auth > 0 { (auth + 8).min(p.len() - 16) } else { 0 }];
        match kind {
            ptype::BIND | ptype::ALTER_CONTEXT => match self.bind(body, kind == ptype::BIND) {
                Some(b) => self.send(header(if kind == ptype::BIND { ptype::BIND_ACK } else { ptype::ALTER_CONTEXT_RESP }, call, b)),
                // bind_nak: reason 0, not specified; versions supported: 5.0
                None if kind == ptype::BIND => self.send(header(ptype::BIND_NAK, call, vec![0, 0, 1, 5, 0])),
                None => self.send(fault_pdu(call, 0, fault::PROTO_ERROR)),
            },
            ptype::REQUEST => {
                if body.len() < 8 {
                    return self.send(fault_pdu(call, 0, fault::PROTO_ERROR));
                }
                let ctx = u16::from_le_bytes([body[4], body[5]]);
                let opnum = u16::from_le_bytes([body[6], body[7]]);
                let stub = &body[if flags & OBJECT_UUID != 0 { 24.min(body.len()) } else { 8 }..];
                if auth > 0 {
                    // srvsvc over SMB is not authenticated again at RPC's level
                    self.partial = None;
                    return self.send(fault_pdu(call, ctx, fault::ACCESS_DENIED));
                }
                if flags & FIRST_FRAG != 0 {
                    self.partial = Some((call, ctx, opnum, Vec::new()));
                }
                let Some((pc, pctx, pop, buf)) = self.partial.as_mut() else { return self.send(fault_pdu(call, ctx, fault::PROTO_ERROR)) };
                if *pc != call || buf.len() + stub.len() > MAX_STUB {
                    self.partial = None;
                    return self.send(fault_pdu(call, ctx, fault::PROTO_ERROR));
                }
                buf.extend_from_slice(stub);
                if flags & LAST_FRAG == 0 {
                    return;
                }
                let (ctx, opnum) = (*pctx, *pop);
                let Some((_, _, _, stub)) = self.partial.take() else { return };
                if !self.contexts.contains(&ctx) {
                    return self.send(fault_pdu(call, ctx, fault::UNK_IF));
                }
                let answer = match opnum {
                    15 => share_enum(&stub, host, false),
                    36 => share_enum(&stub, host, true),
                    16 => share_get_info(&stub, host),
                    21 => server_get_info(&stub, host),
                    _ => None,
                };
                match answer {
                    Some(a) => self.respond(call, ctx, &a),
                    None if matches!(opnum, 15 | 16 | 21 | 36) => self.send(fault_pdu(call, ctx, fault::PROTO_ERROR)),
                    None => self.send(fault_pdu(call, ctx, fault::OP_RNG_ERROR)),
                }
            }
            _ => self.send(fault_pdu(call, 0, fault::PROTO_ERROR)),
        }
    }

    /// bind or alter_context (C706 12.6.4.3): each context accepted if it is srvsvc over NDR 2.0,
    /// bind-time feature negotiation acknowledged with no features; None: not a bind.
    fn bind(&mut self, b: &[u8], first: bool) -> Option<Vec<u8>> {
        // the client's max_xmit_frag (b[0..2]) is no concern of ours; its max_recv_frag is how
        // long our fragments may be
        let recv = u16::from_le_bytes([*b.get(2)?, *b.get(3)?]);
        let assoc = b.get(4..8)?;
        let n = *b.get(8)? as usize;
        if recv >= 1024 {
            self.max_frag = recv as usize;
        }
        let mut r = Vec::new();
        r.extend_from_slice(&(self.max_frag as u16).to_le_bytes());
        r.extend_from_slice(&(self.max_frag as u16).to_le_bytes());
        // the association's group: the client's own when it names one, else ours
        if assoc == [0, 0, 0, 0] {
            r.extend_from_slice(&0x5068_6169u32.to_le_bytes());
        } else {
            r.extend_from_slice(assoc);
        }
        // the secondary address: the pipe's name on a bind; none on alter_context
        if first {
            r.extend_from_slice(&(SEC_ADDR.len() as u16).to_le_bytes());
            r.extend_from_slice(SEC_ADDR);
        } else {
            r.extend_from_slice(&0u16.to_le_bytes());
        }
        // aligned to 4 from the PDU's start (the header is 16)
        while (16 + r.len()) % 4 != 0 {
            r.push(0);
        }
        r.extend_from_slice(&[n as u8, 0, 0, 0]);
        let mut at = 12;
        for _ in 0..n {
            let ctx = u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]);
            let ns = *b.get(at + 2)? as usize;
            let abs = syntax(b.get(at + 4..at + 24)?);
            let mut ts = Vec::new();
            for k in 0..ns {
                ts.push(syntax(b.get(at + 24 + k * 20..at + 44 + k * 20)?));
            }
            at += 24 + ns * 20;
            let (result, reason, chosen) = if ts.iter().any(|t| t.0[..8] == BIND_TIME) {
                // negotiate_ack, no features asked of us kept
                (3u16, 0u16, None)
            } else if (abs.0, abs.1 & 0xffff) != (SRVSVC.0, SRVSVC.1) {
                (2, 1, None) // provider rejection: abstract syntax not supported
            } else if let Some(t) = ts.iter().find(|t| **t == NDR) {
                if !self.contexts.contains(&ctx) && self.contexts.len() < 16 {
                    self.contexts.push(ctx);
                }
                (0, 0, Some(*t))
            } else {
                (2, 2, None) // proposed transfer syntaxes not supported (NDR64 among them)
            };
            r.extend_from_slice(&result.to_le_bytes());
            r.extend_from_slice(&reason.to_le_bytes());
            let (u, v) = chosen.unwrap_or(([0; 16], 0));
            r.extend_from_slice(&u);
            r.extend_from_slice(&v.to_le_bytes());
        }
        Some(r)
    }

    /// A response, in fragments no longer than the client takes.
    fn respond(&mut self, call: u32, ctx: u16, stub: &[u8]) {
        // header 16 + alloc_hint, context, cancel count; the stub's pieces a multiple of 8
        let room = ((self.max_frag - 24) / 8 * 8).max(8);
        let n = stub.len().div_ceil(room).max(1);
        for k in 0..n {
            let piece = &stub[(k * room).min(stub.len())..((k + 1) * room).min(stub.len())];
            let mut b = Vec::with_capacity(8 + piece.len());
            b.extend_from_slice(&((stub.len() - k * room) as u32).to_le_bytes());
            b.extend_from_slice(&ctx.to_le_bytes());
            b.extend_from_slice(&[0, 0]);
            b.extend_from_slice(piece);
            let mut p = header(ptype::RESPONSE, call, b);
            p[3] = if k == 0 { FIRST_FRAG } else { 0 } | if k + 1 == n { LAST_FRAG } else { 0 };
            self.send(p);
        }
    }
}

fn syntax(b: &[u8]) -> Syntax {
    let mut u = [0u8; 16];
    u.copy_from_slice(&b[..16]);
    (u, u32::from_le_bytes([b[16], b[17], b[18], b[19]]))
}

/// A whole PDU: the common header (C706 12.6.3.1), one fragment, little-endian, no authentication.
fn header(kind: u8, call: u32, body: Vec<u8>) -> Vec<u8> {
    let mut p = vec![5, 0, kind, FIRST_FRAG | LAST_FRAG, 0x10, 0, 0, 0];
    p.extend_from_slice(&((16 + body.len()) as u16).to_le_bytes());
    p.extend_from_slice(&0u16.to_le_bytes());
    p.extend_from_slice(&call.to_le_bytes());
    p.extend_from_slice(&body);
    p
}

fn fault_pdu(call: u32, ctx: u16, status: u32) -> Vec<u8> {
    let mut b = 0u32.to_le_bytes().to_vec();
    b.extend_from_slice(&ctx.to_le_bytes());
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&status.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0]);
    header(ptype::FAULT, call, b)
}

/// Reading NDR 2.0, little-endian (C706 14.2): each primitive at its own alignment.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u32(&mut self) -> Option<u32> {
        self.at = self.at.div_ceil(4) * 4;
        let v = u32::from_le_bytes(self.b.get(self.at..self.at + 4)?.try_into().ok()?);
        self.at += 4;
        Some(v)
    }

    /// A conformant varying string of UTF-16 (C706 14.3.4): max count, offset, actual count, the
    /// letters with their NUL.
    fn string(&mut self) -> Option<String> {
        let max = self.u32()? as usize;
        let off = self.u32()? as usize;
        let n = self.u32()? as usize;
        if off != 0 || n > max || n > 4096 {
            return None;
        }
        let raw = self.b.get(self.at..self.at + n * 2)?;
        self.at += n * 2;
        let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        String::from_utf16(&units).ok()
    }

    /// A unique pointer to a string: None (the pointer) when null.
    fn unique_string(&mut self) -> Option<Option<String>> {
        match self.u32()? {
            0 => Some(None),
            _ => self.string().map(Some),
        }
    }
}

/// Writing NDR 2.0: referents numbered as Windows numbers them, from 0x20000 by 4.
struct Writer {
    b: Vec<u8>,
    next: u32,
}

impl Writer {
    fn new() -> Writer {
        Writer { b: Vec::new(), next: 0x0002_0000 }
    }

    fn u32(&mut self, v: u32) {
        while self.b.len() % 4 != 0 {
            self.b.push(0);
        }
        self.b.extend_from_slice(&v.to_le_bytes());
    }

    /// A non-null unique pointer's referent id.
    fn pointer(&mut self) {
        let r = self.next;
        self.next += 4;
        self.u32(r);
    }

    fn string(&mut self, s: &str) {
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        self.u32(units.len() as u32);
        self.u32(0);
        self.u32(units.len() as u32);
        for u in units {
            self.b.extend_from_slice(&u.to_le_bytes());
        }
    }
}

/// The shares a person sees: their own and IPC$, at most MAX_SHARES.
fn listed(host: &Host) -> Vec<ShareEntry> {
    let mut v: Vec<ShareEntry> = host.shares.iter().take(MAX_SHARES).cloned().collect();
    v.push(ShareEntry { name: "IPC$".into(), kind: STYPE_IPC_SPECIAL, remark: "IPC Service".into() });
    v
}

/// NetrShareEnum ([MS-SRVS] 3.1.4.8): levels 0 and 1; 2 and 502 (paths and rights) only for
/// administrators, so never here; others are not levels. `sticky`: NetrShareEnumSticky (opnum
/// 36, 3.1.4.9, the same parameters; Samba's `rpcclient netshareenum` asks it): the shares that
/// stay, so not IPC$.
fn share_enum(stub: &[u8], host: &Host, sticky: bool) -> Option<Vec<u8>> {
    let mut r = Reader { b: stub, at: 0 };
    r.unique_string()?; // ServerName
    let level = r.u32()?;
    let tag = r.u32()?;
    if r.u32()? != 0 {
        // the container the client sends: always empty in practice; one with entries is refused
        let _entries = r.u32()?;
        if r.u32()? != 0 {
            return None;
        }
    }
    let _prefered = r.u32()?;
    let resume = match r.u32()? {
        0 => None,
        _ => Some(r.u32()?),
    };
    let mut w = Writer::new();
    let mut shares = listed(host);
    if sticky {
        shares.retain(|s| s.kind & 0x8000_0000 == 0);
    }
    let from = resume.unwrap_or(0) as usize;
    let status = match level {
        0 | 1 if tag == level => 0,
        0 | 1 => werr::INVALID_PARAMETER,
        2 | 502 => werr::ACCESS_DENIED,
        _ => werr::INVALID_LEVEL,
    };
    w.u32(level);
    w.u32(level);
    if status != 0 {
        w.u32(0);
        w.u32(0); // TotalEntries
    } else {
        let some = shares.get(from..).unwrap_or(&[]);
        w.pointer(); // the container
        w.u32(some.len() as u32);
        w.pointer(); // its array
        w.u32(some.len() as u32);
        // the entries, then the strings their pointers point to, in order (C706 14.3.12.3)
        for s in some {
            w.pointer(); // shiN_netname
            if level == 1 {
                w.u32(s.kind);
                w.pointer(); // shi1_remark
            }
        }
        for s in some {
            w.string(&s.name);
            if level == 1 {
                w.string(&s.remark);
            }
        }
        w.u32(shares.len() as u32); // TotalEntries
    }
    match resume {
        Some(_) => {
            w.pointer();
            w.u32(if status == 0 { shares.len() as u32 } else { 0 });
        }
        None => w.u32(0),
    }
    w.u32(status);
    Some(w.b)
}

/// NetrShareGetInfo ([MS-SRVS] 3.1.4.10): levels 0, 1, 501 and 1005 of a share this person sees.
fn share_get_info(stub: &[u8], host: &Host) -> Option<Vec<u8>> {
    let mut r = Reader { b: stub, at: 0 };
    r.unique_string()?;
    let name = r.string()?;
    let level = r.u32()?;
    let shares = listed(host);
    let found = shares.iter().find(|s| s.name.eq_ignore_ascii_case(&name));
    let status = match (level, found) {
        (0 | 1 | 501 | 1005, Some(_)) => 0,
        (2 | 502 | 503, _) => werr::ACCESS_DENIED,
        (0 | 1 | 501 | 1005, None) => werr::NET_NAME_NOT_FOUND,
        _ => werr::INVALID_LEVEL,
    };
    let mut w = Writer::new();
    w.u32(level);
    match found.filter(|_| status == 0) {
        None => w.u32(0),
        Some(s) => {
            w.pointer();
            match level {
                0 => {
                    w.pointer();
                    w.string(&s.name);
                }
                1005 => w.u32(0), // shi1005_flags: manual caching, as TREE_CONNECT says
                _ => {
                    w.pointer();
                    w.u32(s.kind);
                    w.pointer();
                    if level == 501 {
                        w.u32(0);
                    }
                    w.string(&s.name);
                    w.string(&s.remark);
                }
            }
        }
    }
    w.u32(status);
    Some(w.b)
}

/// NetrServerGetInfo ([MS-SRVS] 3.1.4.17): levels 100 and 101.
fn server_get_info(stub: &[u8], host: &Host) -> Option<Vec<u8>> {
    let mut r = Reader { b: stub, at: 0 };
    r.unique_string()?;
    let level = r.u32()?;
    let mut w = Writer::new();
    w.u32(level);
    let status = match level {
        100 | 101 => 0,
        102 | 502 | 503 => werr::ACCESS_DENIED,
        _ => werr::INVALID_LEVEL,
    };
    if status != 0 {
        w.u32(0);
    } else {
        w.pointer();
        w.u32(500); // PLATFORM_ID_NT
        w.pointer();
        if level == 101 {
            w.u32(6); // version 6.1, as servers that are not Windows tell it
            w.u32(1);
            // SV_TYPE_WORKSTATION | SERVER | SERVER_UNIX | SERVER_NT
            w.u32(0x0000_0001 | 0x0000_0002 | 0x0000_0800 | 0x0000_8000);
            w.pointer();
        }
        w.string(&host.name.to_uppercase());
        if level == 101 {
            w.string(&host.comment);
        }
    }
    w.u32(status);
    Some(w.b)
}

#[cfg(test)]
#[path = "rpc_tests.rs"]
mod tests;
