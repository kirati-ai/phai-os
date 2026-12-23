//! rtnetlink for Phai's own kernel (milestone ค6.4): the `NETLINK_ROUTE` messages Phai's programs send to set
//! an interface up, its addresses (with their lifetimes, `IFA_CACHEINFO`) and its routes, and the kernel's
//! answers to them. Written from the man pages netlink(7), rtnetlink(7), netlink(3), rtnetlink(3), RFC 3549
//! (the format in outline) and the layouts of the documented UAPI headers (linux/netlink.h, linux/rtnetlink.h,
//! linux/if_addr.h, linux/if_link.h); no other kernel's code was read.
//!
//! # Parts
//!
//! - This file: the format both sides share. [`Header`] (`struct nlmsghdr`), [`Messages`] (the messages of
//!   one buffer, each length distrusted), [`Attrs`] (`struct rtattr`, aligned to 4, nested by
//!   [`NLA_F_NESTED`] at most [`MAX_NEST`] deep) and [`Writer`] (messages and attributes written).
//! - [`client`]: the requests a program builds and the answer it reads, lifted from phai-dhcp's
//!   `src/netlink.rs` (its bytes unchanged, a test compares them), so there is one copy of the format.
//! - [`route`]: the kernel's side. [`route::Socket`] is one `AF_NETLINK` socket: it reads the requests a
//!   program sends, asks the IP stack through the [`route::Stack`] trait, and queues the answers, a dump
//!   written as the reader reads it, split to the reader's buffer.
//!
//! Byte order is the machine's own, as netlink(7) says (the layouts are C structs of the host).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod client;
pub mod route;

use alloc::vec::Vec;

/// The length of `struct nlmsghdr` (NLMSG_HDRLEN).
pub const HDR_LEN: usize = 16;
/// The length of `struct rtattr` / `struct nlattr` before the data.
pub const ATTR_HDR_LEN: usize = 4;
/// Attributes nested deeper than this make a request `EINVAL` (the plan's limit; nothing Phai sends nests).
pub const MAX_NEST: usize = 8;

// Message types (linux/netlink.h, linux/rtnetlink.h).
pub const NLMSG_NOOP: u16 = 1;
pub const NLMSG_ERROR: u16 = 2;
pub const NLMSG_DONE: u16 = 3;
pub const NLMSG_OVERRUN: u16 = 4;
/// Types below this are netlink's own; requests below it are ignored.
pub const NLMSG_MIN_TYPE: u16 = 16;
pub const RTM_NEWLINK: u16 = 16;
pub const RTM_DELLINK: u16 = 17;
pub const RTM_GETLINK: u16 = 18;
pub const RTM_SETLINK: u16 = 19;
pub const RTM_NEWADDR: u16 = 20;
pub const RTM_DELADDR: u16 = 21;
pub const RTM_GETADDR: u16 = 22;
pub const RTM_NEWROUTE: u16 = 24;
pub const RTM_DELROUTE: u16 = 25;
pub const RTM_GETROUTE: u16 = 26;

// nlmsg_flags (linux/netlink.h).
pub const NLM_F_REQUEST: u16 = 0x1;
pub const NLM_F_MULTI: u16 = 0x2;
pub const NLM_F_ACK: u16 = 0x4;
pub const NLM_F_ECHO: u16 = 0x8;
pub const NLM_F_DUMP_INTR: u16 = 0x10;
// For GET requests.
pub const NLM_F_ROOT: u16 = 0x100;
pub const NLM_F_MATCH: u16 = 0x200;
pub const NLM_F_ATOMIC: u16 = 0x400;
pub const NLM_F_DUMP: u16 = NLM_F_ROOT | NLM_F_MATCH;
// For NEW requests.
pub const NLM_F_REPLACE: u16 = 0x100;
pub const NLM_F_EXCL: u16 = 0x200;
pub const NLM_F_CREATE: u16 = 0x400;
pub const NLM_F_APPEND: u16 = 0x800;
// For ACK messages: only the request's header is echoed, not its payload.
pub const NLM_F_CAPPED: u16 = 0x100;

// Attribute type bits (linux/netlink.h).
pub const NLA_F_NESTED: u16 = 0x8000;
pub const NLA_F_NET_BYTEORDER: u16 = 0x4000;
pub const NLA_TYPE_MASK: u16 = !(NLA_F_NESTED | NLA_F_NET_BYTEORDER);

// Address families.
pub const AF_UNSPEC: u8 = 0;
pub const AF_INET: u8 = 2;
pub const AF_INET6: u8 = 10;

// The errors the kernel side gives, as positive errno numbers (asm-generic/errno-base.h, errno.h).
pub const EPERM: i32 = 1;
pub const ENOENT: i32 = 2;
pub const EAGAIN: i32 = 11;
pub const EEXIST: i32 = 17;
pub const ENODEV: i32 = 19;
pub const EINVAL: i32 = 22;
pub const ERANGE: i32 = 34;
pub const EBUSY: i32 = 16;
pub const EOPNOTSUPP: i32 = 95;
pub const EAFNOSUPPORT: i32 = 97;
pub const EADDRNOTAVAIL: i32 = 99;
pub const ENETUNREACH: i32 = 101;
pub const ENOBUFS: i32 = 105;
pub const EMSGSIZE: i32 = 90;

/// NLMSG_ALIGN / RTA_ALIGN: up to a multiple of 4, without overflowing.
pub const fn align4(n: usize) -> usize {
    n.saturating_add(3) & !3
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?))
}

/// `struct nlmsghdr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Header {
    pub len: u32,
    pub kind: u16,
    pub flags: u16,
    pub seq: u32,
    pub pid: u32,
}

impl Header {
    /// The header at the start of `b`, whatever its length says (None when `b` is shorter than a header).
    pub fn parse(b: &[u8]) -> Option<Header> {
        Some(Header {
            len: u32_at(b, 0)?,
            kind: u16_at(b, 4)?,
            flags: u16_at(b, 6)?,
            seq: u32_at(b, 8)?,
            pid: u32_at(b, 12)?,
        })
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.len.to_ne_bytes());
        out.extend_from_slice(&self.kind.to_ne_bytes());
        out.extend_from_slice(&self.flags.to_ne_bytes());
        out.extend_from_slice(&self.seq.to_ne_bytes());
        out.extend_from_slice(&self.pid.to_ne_bytes());
    }
}

/// One message of a buffer: its header and the bytes after the header up to its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub header: Header,
    pub payload: &'a [u8],
}

/// A message whose length is smaller than a header or runs past the buffer: the rest of the buffer cannot be
/// read. `header` is what was read of it (None when fewer than 16 bytes were left), to echo in the error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadMessage {
    pub header: Option<Header>,
}

/// The messages of one buffer, in order. Each `nlmsg_len` is checked against the header's size and the bytes
/// left; the first bad one is given as an error and ends the walk (nothing after it can be found). Fewer than
/// 16 bytes left after a whole message are padding and are skipped.
pub struct Messages<'a> {
    buf: &'a [u8],
    pos: usize,
    done: bool,
}

impl<'a> Messages<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Messages { buf, pos: 0, done: false }
    }
}

impl<'a> Iterator for Messages<'a> {
    type Item = Result<Message<'a>, BadMessage>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let rest = self.buf.get(self.pos..).unwrap_or(&[]);
        if rest.len() < HDR_LEN {
            self.done = true;
            return None;
        }
        let header = Header::parse(rest)?;
        let len = header.len as usize;
        if len < HDR_LEN || len > rest.len() {
            self.done = true;
            return Some(Err(BadMessage { header: Some(header) }));
        }
        self.pos = self.pos.saturating_add(align4(len)).min(self.buf.len());
        Some(Ok(Message { header, payload: &rest[HDR_LEN..len] }))
    }
}

/// One attribute: its type without the two flag bits, whether it says it is nested, and its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr<'a> {
    pub kind: u16,
    pub nested: bool,
    pub data: &'a [u8],
}

impl<'a> Attr<'a> {
    pub fn u8(&self) -> Option<u8> {
        match self.data {
            [v] => Some(*v),
            _ => None,
        }
    }
    pub fn u16(&self) -> Option<u16> {
        (self.data.len() == 2).then(|| u16_at(self.data, 0)).flatten()
    }
    pub fn u32(&self) -> Option<u32> {
        (self.data.len() == 4).then(|| u32_at(self.data, 0)).flatten()
    }
    /// The attributes inside this one.
    pub fn attrs(&self) -> Attrs<'a> {
        Attrs::new(self.data)
    }
}

/// An attribute shorter than its own header, or longer than the bytes left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadAttr;

/// The attributes of one area, in order; the first bad one ends the walk.
pub struct Attrs<'a> {
    buf: &'a [u8],
    pos: usize,
    done: bool,
}

impl<'a> Attrs<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Attrs { buf, pos: 0, done: false }
    }
}

impl<'a> Iterator for Attrs<'a> {
    type Item = Result<Attr<'a>, BadAttr>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let rest = self.buf.get(self.pos..).unwrap_or(&[]);
        if rest.len() < ATTR_HDR_LEN {
            // Fewer than 4 bytes: padding when zero, a broken attribute otherwise.
            self.done = true;
            return if rest.iter().all(|&b| b == 0) { None } else { Some(Err(BadAttr)) };
        }
        let (len, kind) = (u16_at(rest, 0)? as usize, u16_at(rest, 2)?);
        if len < ATTR_HDR_LEN || len > rest.len() {
            self.done = true;
            return Some(Err(BadAttr));
        }
        self.pos = self.pos.saturating_add(align4(len)).min(self.buf.len());
        Some(Ok(Attr { kind: kind & NLA_TYPE_MASK, nested: kind & NLA_F_NESTED != 0, data: &rest[ATTR_HDR_LEN..len] }))
    }
}

/// Checks an area of attributes whole: every length, and every attribute marked nested, at most
/// [`MAX_NEST`] deep. Err(EINVAL) otherwise. Iterative, so a hostile depth costs no stack.
pub fn check_attrs(area: &[u8]) -> Result<(), i32> {
    let mut stack: [&[u8]; MAX_NEST + 1] = [&[]; MAX_NEST + 1];
    let mut depth = 0usize;
    stack[0] = area;
    // Each level holds the bytes still to walk.
    loop {
        let cur = stack[depth];
        let mut it = Attrs::new(cur);
        match it.next() {
            None => {
                if depth == 0 {
                    return Ok(());
                }
                depth -= 1;
            }
            Some(Err(BadAttr)) => return Err(EINVAL),
            Some(Ok(a)) => {
                stack[depth] = cur.get(it.pos..).unwrap_or(&[]);
                if a.nested {
                    if depth == MAX_NEST {
                        return Err(EINVAL);
                    }
                    depth += 1;
                    stack[depth] = a.data;
                }
            }
        }
    }
}

/// Lifted from phai-dhcp's `attr`: one attribute, its length, type, data and the padding to 4. Data longer
/// than an attribute can say (65,531 bytes) is not written and false is returned.
pub fn push_attr(b: &mut Vec<u8>, kind: u16, data: &[u8]) -> bool {
    let len = ATTR_HDR_LEN + data.len();
    if len > u16::MAX as usize {
        return false;
    }
    b.extend_from_slice(&(len as u16).to_ne_bytes());
    b.extend_from_slice(&kind.to_ne_bytes());
    b.extend_from_slice(data);
    while !b.len().is_multiple_of(4) {
        b.push(0); // RTA_ALIGN
    }
    true
}

/// Writes messages one after the other into one buffer: `begin`, the fixed part with `push`, attributes,
/// `end` (which writes the length and pads to 4).
#[derive(Default)]
pub struct Writer {
    buf: Vec<u8>,
    start: Option<usize>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self, kind: u16, flags: u16, seq: u32, pid: u32) {
        self.start = Some(self.buf.len());
        Header { len: 0, kind, flags, seq, pid }.write(&mut self.buf);
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn attr(&mut self, kind: u16, data: &[u8]) -> bool {
        push_attr(&mut self.buf, kind, data)
    }

    /// Starts a nested attribute; give what it returns to `nest_end`.
    pub fn nest_begin(&mut self, kind: u16) -> usize {
        let at = self.buf.len();
        push_attr(&mut self.buf, kind | NLA_F_NESTED, &[]);
        at
    }

    /// Ends the nest begun at `at`, writing its length. A nest longer than an attribute can say (65,535
    /// bytes), or an `at` that is not a nest's start, is refused as `attr` refuses: false is returned and
    /// the nest, with everything put in it, is taken out of the message, so no false length is written.
    pub fn nest_end(&mut self, at: usize) -> bool {
        let start = self.start.map_or(0, |s| s + HDR_LEN);
        if at < start || at.saturating_add(ATTR_HDR_LEN) > self.buf.len() {
            return false;
        }
        let len = self.buf.len() - at;
        if len > u16::MAX as usize {
            self.buf.truncate(at);
            return false;
        }
        self.buf[at..at + 2].copy_from_slice(&(len as u16).to_ne_bytes());
        true
    }

    pub fn end(&mut self) {
        if let Some(s) = self.start.take() {
            let len = (self.buf.len() - s) as u32;
            self.buf[s..s + 4].copy_from_slice(&len.to_ne_bytes());
            while !self.buf.len().is_multiple_of(4) {
                self.buf.push(0);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn into_bytes(mut self) -> Vec<u8> {
        self.end();
        self.buf
    }
}

/// An `NLMSG_ERROR`'s payload (`struct nlmsgerr`): the error (0 for an acknowledgement, a negative errno
/// otherwise) and the header of the request it answers.
pub fn parse_error(payload: &[u8]) -> Option<(i32, Header)> {
    Some((u32_at(payload, 0)? as i32, Header::parse(payload.get(4..)?)?))
}
