//! Phai's own Wayland, written from the protocol's specification
//! (<https://wayland.freedesktop.org/docs/html/ch04.html>, "Wire Format").
//!
//! This first piece is the wire format: how one request or event is laid out in bytes. A message
//! is a header of two 32-bit words - the object's id, then the message's size in bytes (upper 16
//! bits) and its opcode (lower 16) - followed by its arguments, each a multiple of 4 bytes. Words
//! are in the machine's own byte order, because both ends are on one machine.
//!
//! The bytes do not say what the arguments are: the reader must know the message's signature
//! from the protocol's XML. So [`decode`] takes the signature, as a list of [`ArgType`].
//! File descriptors travel beside the bytes (SCM_RIGHTS on the socket), not in them; an `Fd`
//! argument takes no bytes here.

pub mod protocol;
#[cfg(unix)]
pub mod socket;
#[cfg(unix)]
pub mod server;

use std::fmt;

/// The kinds of argument the specification defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgType {
    Int,
    Uint,
    Fixed,
    /// A string; `nullable` says whether the protocol allows it to be absent.
    String { nullable: bool },
    /// Another object's id; 0 means none, allowed only when `nullable`.
    Object { nullable: bool },
    NewId,
    Array,
    Fd,
}

/// One argument's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Int(i32),
    Uint(u32),
    /// A signed 24.8 fixed-point number, as its raw 32 bits. [`Fixed`] converts.
    Fixed(Fixed),
    /// `None` is the null string.
    String(Option<String>),
    /// 0 is the null object.
    Object(u32),
    NewId(u32),
    Array(Vec<u8>),
    /// A file descriptor, carried beside the bytes; here only its place in the message.
    Fd,
}

/// The protocol's signed 24.8 fixed-point number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixed(pub i32);

impl Fixed {
    pub fn from_f64(v: f64) -> Fixed {
        Fixed((v * 256.0).round() as i32)
    }
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 256.0
    }
    pub fn from_int(v: i32) -> Fixed {
        Fixed(v << 8)
    }
}

/// A request (client to compositor) or an event (compositor to client).
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub object: u32,
    pub opcode: u16,
    pub args: Vec<Arg>,
}

/// The header's size, in bytes.
pub const HEADER_LEN: usize = 8;

/// What is wrong with a message's bytes, or with a message being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Fewer bytes than the header says; read more from the socket and try again.
    Incomplete { needed: usize, have: usize },
    /// The header's size is smaller than a header or not a multiple of 4.
    BadSize(u16),
    /// The arguments ran past the size the header gave.
    Overrun,
    /// The arguments ended before the size the header gave.
    Leftover(usize),
    /// A string's bytes did not end in its NUL.
    NoNul,
    /// A string was not UTF-8 (the specification requires it).
    NotUtf8,
    /// A null string or object where the protocol does not allow one.
    UnexpectedNull,
    /// A new_id of 0, which the specification never allows.
    ZeroNewId,
    /// An argument's value does not match the signature at that place.
    WrongType(usize),
    /// The message would be over 65535 bytes, the most a header can say.
    TooLong(usize),
    /// A string holds a NUL of its own, which the wire cannot carry.
    NulInString,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Incomplete { needed, have } => write!(f, "need {needed} bytes, have {have}"),
            Error::BadSize(s) => write!(f, "message size {s} is impossible"),
            Error::Overrun => write!(f, "arguments run past the message"),
            Error::Leftover(n) => write!(f, "{n} bytes left after the arguments"),
            Error::NoNul => write!(f, "string without its terminating NUL"),
            Error::NotUtf8 => write!(f, "string is not UTF-8"),
            Error::UnexpectedNull => write!(f, "null where the protocol forbids it"),
            Error::ZeroNewId => write!(f, "new_id of 0"),
            Error::WrongType(i) => write!(f, "argument {i} does not match the signature"),
            Error::TooLong(n) => write!(f, "message of {n} bytes is over 65535"),
            Error::NulInString => write!(f, "string holds a NUL"),
        }
    }
}

impl std::error::Error for Error {}

fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

/// Writes one message, checking each argument against its signature.
pub fn encode(msg: &Message, signature: &[ArgType], out: &mut Vec<u8>) -> Result<(), Error> {
    if msg.args.len() != signature.len() {
        return Err(Error::WrongType(msg.args.len().min(signature.len())));
    }
    let start = out.len();
    out.extend_from_slice(&msg.object.to_ne_bytes());
    out.extend_from_slice(&[0; 4]); // size and opcode, once the size is known
    for (i, (arg, ty)) in msg.args.iter().zip(signature).enumerate() {
        match (arg, ty) {
            (Arg::Int(v), ArgType::Int) => out.extend_from_slice(&v.to_ne_bytes()),
            (Arg::Uint(v), ArgType::Uint) => out.extend_from_slice(&v.to_ne_bytes()),
            (Arg::Fixed(v), ArgType::Fixed) => out.extend_from_slice(&v.0.to_ne_bytes()),
            (Arg::Object(v), ArgType::Object { nullable }) => {
                if *v == 0 && !nullable {
                    out.truncate(start);
                    return Err(Error::UnexpectedNull);
                }
                out.extend_from_slice(&v.to_ne_bytes());
            }
            (Arg::NewId(v), ArgType::NewId) => {
                if *v == 0 {
                    out.truncate(start);
                    return Err(Error::ZeroNewId);
                }
                out.extend_from_slice(&v.to_ne_bytes());
            }
            (Arg::String(None), ArgType::String { nullable }) => {
                if !nullable {
                    out.truncate(start);
                    return Err(Error::UnexpectedNull);
                }
                out.extend_from_slice(&0u32.to_ne_bytes());
            }
            (Arg::String(Some(s)), ArgType::String { .. }) => {
                if s.as_bytes().contains(&0) {
                    out.truncate(start);
                    return Err(Error::NulInString);
                }
                let len = s.len() + 1; // with its NUL
                out.extend_from_slice(&(len as u32).to_ne_bytes());
                out.extend_from_slice(s.as_bytes());
                out.resize(out.len() + pad4(len) - s.len(), 0);
            }
            (Arg::Array(a), ArgType::Array) => {
                out.extend_from_slice(&(a.len() as u32).to_ne_bytes());
                out.extend_from_slice(a);
                out.resize(out.len() + pad4(a.len()) - a.len(), 0);
            }
            (Arg::Fd, ArgType::Fd) => {}
            _ => {
                out.truncate(start);
                return Err(Error::WrongType(i));
            }
        }
    }
    let size = out.len() - start;
    if size > u16::MAX as usize {
        out.truncate(start);
        return Err(Error::TooLong(size));
    }
    let word = ((size as u32) << 16) | msg.opcode as u32;
    out[start + 4..start + 8].copy_from_slice(&word.to_ne_bytes());
    Ok(())
}

/// Reads a message's header: its object, opcode and whole size in bytes. Enough to find the
/// object, and from it the signature, before [`decode`].
pub fn header(bytes: &[u8]) -> Result<(u32, u16, usize), Error> {
    if bytes.len() < HEADER_LEN {
        return Err(Error::Incomplete { needed: HEADER_LEN, have: bytes.len() });
    }
    let object = u32::from_ne_bytes(bytes[0..4].try_into().unwrap());
    let word = u32::from_ne_bytes(bytes[4..8].try_into().unwrap());
    let size = (word >> 16) as u16;
    if (size as usize) < HEADER_LEN || size % 4 != 0 {
        return Err(Error::BadSize(size));
    }
    Ok((object, word as u16, size as usize))
}

/// Reads one message from the front of `bytes`, given its signature. Returns the message and
/// how many bytes it took; the rest of `bytes` is the next message.
pub fn decode(bytes: &[u8], signature: &[ArgType]) -> Result<(Message, usize), Error> {
    let (object, opcode, size) = header(bytes)?;
    if bytes.len() < size {
        return Err(Error::Incomplete { needed: size, have: bytes.len() });
    }
    let body = &bytes[HEADER_LEN..size];
    let mut at = 0;
    let word = |at: &mut usize| -> Result<u32, Error> {
        let w = body.get(*at..*at + 4).ok_or(Error::Overrun)?;
        *at += 4;
        Ok(u32::from_ne_bytes(w.try_into().unwrap()))
    };
    let mut args = Vec::with_capacity(signature.len());
    for ty in signature {
        let arg = match *ty {
            ArgType::Int => Arg::Int(word(&mut at)? as i32),
            ArgType::Uint => Arg::Uint(word(&mut at)?),
            ArgType::Fixed => Arg::Fixed(Fixed(word(&mut at)? as i32)),
            ArgType::Object { nullable } => {
                let id = word(&mut at)?;
                if id == 0 && !nullable {
                    return Err(Error::UnexpectedNull);
                }
                Arg::Object(id)
            }
            ArgType::NewId => {
                let id = word(&mut at)?;
                if id == 0 {
                    return Err(Error::ZeroNewId);
                }
                Arg::NewId(id)
            }
            ArgType::String { nullable } => {
                let len = word(&mut at)? as usize;
                if len == 0 {
                    if !nullable {
                        return Err(Error::UnexpectedNull);
                    }
                    Arg::String(None)
                } else {
                    let raw = body.get(at..at + pad4(len)).ok_or(Error::Overrun)?;
                    if raw[len - 1] != 0 {
                        return Err(Error::NoNul);
                    }
                    let text = std::str::from_utf8(&raw[..len - 1]).map_err(|_| Error::NotUtf8)?;
                    if text.as_bytes().contains(&0) {
                        return Err(Error::NulInString);
                    }
                    at += pad4(len);
                    Arg::String(Some(text.to_string()))
                }
            }
            ArgType::Array => {
                let len = word(&mut at)? as usize;
                let raw = body.get(at..at + pad4(len)).ok_or(Error::Overrun)?;
                at += pad4(len);
                Arg::Array(raw[..len].to_vec())
            }
            ArgType::Fd => Arg::Fd,
        };
        args.push(arg);
    }
    if at != body.len() {
        return Err(Error::Leftover(body.len() - at));
    }
    Ok((Message { object, opcode, args }, size))
}

/// The widest or tallest buffer the compositor takes (16384, as large as a GPU texture goes), and
/// the most pixels in one (2^25: 8K at 4 bytes a pixel is 128 MiB). A program asking for more is
/// told it is wrong and let go, never given 65536 x 65536 = 16 GiB of the compositor's memory
/// (the audit of 2026-12-10, HIGH-05).
pub const MAX_SIDE: i32 = 16384;
pub const MAX_PIXELS: usize = 1 << 25;
/// Descriptors a client may have sent ahead of the requests that take them (libwayland's buffer
/// holds 28 a message); more is a program filling the compositor's table, which is let go.
pub const MAX_QUEUED_FDS: usize = 128;

/// Whether a wl_shm buffer (wl_shm_pool.create_buffer: offset, width, height, stride in bytes;
/// 4 bytes a pixel) lies wholly inside a pool of `pool` bytes, within [`MAX_SIDE`] and
/// [`MAX_PIXELS`]. The reason when not.
pub fn shm_buffer_fits(pool: usize, offset: i32, width: i32, height: i32, stride: i32) -> Result<(), &'static str> {
    if width <= 0 || height <= 0 {
        return Err("a buffer of no size");
    }
    if width > MAX_SIDE || height > MAX_SIDE || width as usize * height as usize > MAX_PIXELS {
        return Err("a buffer larger than the compositor takes");
    }
    if offset < 0 || (stride as i64) < width as i64 * 4 {
        return Err("a stride shorter than its row, or an offset before the pool");
    }
    // the last row needs only its own pixels, not a whole stride
    let end = offset as u64 + stride as u64 * (height as u64 - 1) + width as u64 * 4;
    if end > pool as u64 {
        return Err("a buffer outside its pool");
    }
    Ok(())
}

/// As [`shm_buffer_fits`] for NV12 (`wl_shm.format.nv12`): the brightness, a byte a pixel, and straight after it the colours, a pair of
/// bytes for each four pixels, their rows as long.
pub fn nv12_buffer_fits(pool: usize, offset: i32, width: i32, height: i32, stride: i32) -> Result<(), &'static str> {
    if width <= 0 || height <= 0 || width % 2 != 0 || height % 2 != 0 {
        return Err("a film's picture of no size, or an odd one");
    }
    if width > MAX_SIDE || height > MAX_SIDE || width as usize * height as usize > MAX_PIXELS {
        return Err("a buffer larger than the compositor takes");
    }
    if offset < 0 || stride < width {
        return Err("a stride shorter than its row, or an offset before the pool");
    }
    let rows = height as u64 + height as u64 / 2;
    if offset as u64 + stride as u64 * (rows - 1) + width as u64 > pool as u64 {
        return Err("a buffer outside its pool");
    }
    Ok(())
}

/// Whether a picture of `w` x `h` (a viewport's destination) is within the limits.
pub fn picture_fits(w: usize, h: usize) -> bool {
    w <= MAX_SIDE as usize && h <= MAX_SIDE as usize && w.saturating_mul(h) <= MAX_PIXELS
}

#[cfg(test)]
mod limits_tests {
    use super::*;

    #[test]
    fn a_film_s_buffer_fits_its_pool() {
        let fits = |pool, o, w, h, s| nv12_buffer_fits(pool, o, w, h, s).is_ok();
        let whole = 1920 * 1080 * 3 / 2;
        assert!(fits(whole, 0, 1920, 1080, 1920) && !fits(whole - 1, 0, 1920, 1080, 1920) && !fits(whole, 1, 1920, 1080, 1920));
        // the last row needs its own bytes alone
        assert!(fits(64 * 2 + 16, 0, 16, 2, 64) && !fits(64 * 2 + 15, 0, 16, 2, 64));
        for (o, w, h, s) in [(0, 0, 2, 2), (0, 2, 0, 2), (0, -2, 2, 2), (0, 3, 2, 4), (0, 2, 3, 2), (0, 4, 2, 2), (-1, 2, 2, 2), (0, i32::MAX - 1, 2, i32::MAX), (0, 16, 2, i32::MAX), (i32::MAX, 2, 2, 2)] {
            assert!(!fits(1 << 20, o, w, h, s), "{o} {w} {h} {s}");
        }
    }

    /// HIGH-05: a buffer is inside its pool and no larger than the limits; every edge tried.
    #[test]
    fn a_buffer_fits_its_pool_and_the_limits() {
        let pool = 800 * 600 * 4;
        assert_eq!(shm_buffer_fits(pool, 0, 800, 600, 3200), Ok(()));
        assert!(shm_buffer_fits(pool, 4, 800, 600, 3200).is_err(), "one pixel past the end");
        assert_eq!(shm_buffer_fits(pool, 0, 400, 600, 3200), Ok(()), "a wider stride");
        assert_eq!(shm_buffer_fits(pool - 1600, 0, 400, 600, 3200), Ok(()), "the last row needs only its pixels");
        assert!(shm_buffer_fits(pool, 0, 800, 600, 3196).is_err(), "a stride shorter than its row");
        assert!(shm_buffer_fits(pool, -4, 800, 600, 3200).is_err());
        assert!(shm_buffer_fits(pool, 0, 0, 600, 3200).is_err() && shm_buffer_fits(pool, 0, 800, -1, 3200).is_err());
        // 65536 x 65536 (16 GiB) and the largest numbers there are
        assert!(shm_buffer_fits(usize::MAX, 0, 65536, 65536, 65536 * 4).is_err());
        assert!(shm_buffer_fits(usize::MAX, i32::MAX, i32::MAX, i32::MAX, i32::MAX).is_err());
        assert!(shm_buffer_fits(usize::MAX, 0, 16384, 16384, 16384 * 4).is_err(), "2^28 pixels");
        assert_eq!(shm_buffer_fits(usize::MAX, 0, 7680, 4320, 7680 * 4), Ok(()), "8K");
        assert!(picture_fits(7680, 4320) && !picture_fits(16385, 1) && !picture_fits(usize::MAX, usize::MAX) && !picture_fits(16384, 16384));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: ArgType = ArgType::String { nullable: false };
    const SN: ArgType = ArgType::String { nullable: true };

    fn words(ws: &[u32]) -> Vec<u8> {
        ws.iter().flat_map(|w| w.to_ne_bytes()).collect()
    }

    #[test]
    fn get_registry_bytes() {
        // wl_display (object 1) request 1, get_registry(new_id 2): 12 bytes.
        let msg = Message { object: 1, opcode: 1, args: vec![Arg::NewId(2)] };
        let mut out = Vec::new();
        encode(&msg, &[ArgType::NewId], &mut out).unwrap();
        assert_eq!(out, words(&[1, (12 << 16) | 1, 2]));
        assert_eq!(decode(&out, &[ArgType::NewId]).unwrap(), (msg, 12));
    }

    #[test]
    fn registry_global_event() {
        // wl_registry.global(name: uint, interface: string, version: uint)
        let sig = [ArgType::Uint, S, ArgType::Uint];
        let msg = Message {
            object: 2,
            opcode: 0,
            args: vec![Arg::Uint(1), Arg::String(Some("wl_compositor".into())), Arg::Uint(6)],
        };
        let mut out = Vec::new();
        encode(&msg, &sig, &mut out).unwrap();
        // header 8 + name 4 + length 4 + "wl_compositor\0" (14, padded to 16) + version 4
        assert_eq!(out.len(), 36);
        assert_eq!(&out[16..30], b"wl_compositor\0");
        assert_eq!(&out[30..32], &[0, 0]);
        assert_eq!(decode(&out, &sig).unwrap(), (msg, 36));
    }

    #[test]
    fn strings_pad_to_four_and_thai_is_utf8() {
        for s in ["", "abc", "abcd", "ไผ่"] {
            let msg = Message { object: 3, opcode: 2, args: vec![Arg::String(Some(s.into()))] };
            let mut out = Vec::new();
            encode(&msg, &[S], &mut out).unwrap();
            assert_eq!(out.len() % 4, 0, "{s:?}");
            assert_eq!(out.len(), 12 + pad4(s.len() + 1), "{s:?}");
            assert_eq!(decode(&out, &[S]).unwrap().0, msg);
        }
    }

    #[test]
    fn null_string_and_object() {
        let sig = [SN, ArgType::Object { nullable: true }];
        let msg = Message { object: 4, opcode: 0, args: vec![Arg::String(None), Arg::Object(0)] };
        let mut out = Vec::new();
        encode(&msg, &sig, &mut out).unwrap();
        assert_eq!(out, words(&[4, 16 << 16, 0, 0]));
        assert_eq!(decode(&out, &sig).unwrap().0, msg);
        // The same bytes against a signature that forbids null.
        assert_eq!(decode(&out, &[S, ArgType::Object { nullable: true }]), Err(Error::UnexpectedNull));
        let mut fresh = Vec::new();
        assert_eq!(encode(&msg, &[S, sig[1]], &mut fresh), Err(Error::UnexpectedNull));
        assert!(fresh.is_empty(), "a refused message leaves nothing behind");
    }

    #[test]
    fn array_fixed_int_and_fd() {
        let sig = [ArgType::Array, ArgType::Fixed, ArgType::Int, ArgType::Fd];
        let msg = Message {
            object: 9,
            opcode: 5,
            args: vec![Arg::Array(vec![1, 2, 3, 4, 5]), Arg::Fixed(Fixed::from_f64(-1.5)), Arg::Int(-7), Arg::Fd],
        };
        let mut out = Vec::new();
        encode(&msg, &sig, &mut out).unwrap();
        assert_eq!(out.len(), 8 + 4 + 8 + 4 + 4);
        assert_eq!(decode(&out, &sig).unwrap().0, msg);
        assert_eq!(Fixed::from_f64(-1.5).to_f64(), -1.5);
        assert_eq!(Fixed::from_int(3).to_f64(), 3.0);
    }

    #[test]
    fn two_messages_back_to_back() {
        let a = Message { object: 1, opcode: 0, args: vec![Arg::NewId(3)] };
        let b = Message { object: 2, opcode: 0, args: vec![Arg::Uint(7), Arg::NewId(4)] };
        let mut out = Vec::new();
        encode(&a, &[ArgType::NewId], &mut out).unwrap();
        encode(&b, &[ArgType::Uint, ArgType::NewId], &mut out).unwrap();
        let (first, used) = decode(&out, &[ArgType::NewId]).unwrap();
        assert_eq!(first, a);
        assert_eq!(decode(&out[used..], &[ArgType::Uint, ArgType::NewId]).unwrap().0, b);
    }

    #[test]
    fn short_and_broken_bytes() {
        let full = words(&[1, (12 << 16) | 1, 2]);
        assert_eq!(decode(&full[..5], &[ArgType::NewId]), Err(Error::Incomplete { needed: 8, have: 5 }));
        assert_eq!(decode(&full[..10], &[ArgType::NewId]), Err(Error::Incomplete { needed: 12, have: 10 }));
        assert_eq!(header(&words(&[1, 6 << 16])), Err(Error::BadSize(6)));
        assert_eq!(header(&words(&[1, 10 << 16])), Err(Error::BadSize(10)));
        assert_eq!(decode(&full, &[ArgType::NewId, ArgType::Uint]), Err(Error::Overrun));
        assert_eq!(decode(&full, &[]), Err(Error::Leftover(4)));
        assert_eq!(decode(&words(&[1, 12 << 16, 0]), &[ArgType::NewId]), Err(Error::ZeroNewId));
    }

    #[test]
    fn bad_strings() {
        // Length 4 claims "abc\0", but the last byte is 'd'.
        let mut no_nul = words(&[1, 16 << 16, 4]);
        no_nul.extend_from_slice(b"abcd");
        assert_eq!(decode(&no_nul, &[S]), Err(Error::NoNul));
        let mut not_utf8 = words(&[1, 16 << 16, 3]);
        not_utf8.extend_from_slice(&[0xff, 0xfe, 0, 0]);
        assert_eq!(decode(&not_utf8, &[S]), Err(Error::NotUtf8));
        let mut inner_nul = words(&[1, 16 << 16, 4]);
        inner_nul.extend_from_slice(b"a\0b\0");
        assert_eq!(decode(&inner_nul, &[S]), Err(Error::NulInString));
        let msg = Message { object: 1, opcode: 0, args: vec![Arg::String(Some("a\0b".into()))] };
        assert_eq!(encode(&msg, &[S], &mut Vec::new()), Err(Error::NulInString));
    }

    #[test]
    fn wrong_types_and_too_long() {
        let msg = Message { object: 1, opcode: 0, args: vec![Arg::Int(1)] };
        assert_eq!(encode(&msg, &[ArgType::Uint], &mut Vec::new()), Err(Error::WrongType(0)));
        assert_eq!(encode(&msg, &[], &mut Vec::new()), Err(Error::WrongType(0)));
        let big = Message { object: 1, opcode: 0, args: vec![Arg::Array(vec![0; 70_000])] };
        assert!(matches!(encode(&big, &[ArgType::Array], &mut Vec::new()), Err(Error::TooLong(_))));
    }
}
