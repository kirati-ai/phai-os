//! Microsoft SQL Server's protocol, TDS 7.4, written from its specification ([MS-TDS], Microsoft's
//! open specifications): PRELOGIN with TLS carried inside it as TDS does it, LOGIN7 with SQL
//! Server's own logins, SQL batches, RPC calls of sp_executesql for statements with values, and
//! the token stream that comes back, every column type read as text. TLS itself is Windows'
//! (SChannel through native-tls); none of it is written here.
//!
//! Text in `char` / `varchar` / `text` columns is decoded by its collation's code page: Thai
//! (874), Western (1252) and UTF-8 exactly; any other code page keeps its ASCII and shows each
//! other byte as U+FFFD (cast such a column to `nvarchar` to see it whole). `nchar` / `nvarchar`
//! are UTF-16 and always whole.

use std::io::{Read, Write};
use crate::net::Socket;
use std::time::Duration;

use crate::wire::Result1;
use crate::Column;
pub use crate::pg::Login;

// --- packets (MS-TDS 2.2.3) -------------------------------------------------------------------

const PT_BATCH: u8 = 0x01;
const PT_RPC: u8 = 0x03;
const PT_LOGIN7: u8 = 0x10;
const PT_PRELOGIN: u8 = 0x12;

/// The packet size asked for at login; the server may say another (ENVCHANGE 4).
const PACKET: usize = 4096;

/// TDS 7.4, as LOGIN7 names it.
const TDS74: u32 = 0x7400_0004;

const ENCRYPT_OFF: u8 = 0;
const ENCRYPT_ON: u8 = 1;
const ENCRYPT_NOT_SUP: u8 = 2;
const ENCRYPT_REQ: u8 = 3;

/// `payload` cut into TDS packets of at most `size` bytes each (header included): the 8-byte
/// header (type, status with end-of-message on the last, length big-endian, SPID 0, packet id
/// counting from `id`, window 0) before each piece.
fn packets(ty: u8, payload: &[u8], size: usize, id: &mut u8) -> Vec<u8> {
    let room = size.max(512) - 8;
    let mut out = Vec::with_capacity(payload.len() + 8 * (payload.len() / room + 1));
    let mut pieces: Vec<&[u8]> = payload.chunks(room).collect();
    if pieces.is_empty() {
        pieces.push(&[]);
    }
    let n = pieces.len();
    for (i, p) in pieces.into_iter().enumerate() {
        out.push(ty);
        out.push(if i + 1 == n { 0x01 } else { 0x00 });
        out.extend_from_slice(&((p.len() + 8) as u16).to_be_bytes());
        out.extend_from_slice(&[0, 0, *id, 0]);
        *id = id.wrapping_add(1);
        out.extend_from_slice(p);
    }
    out
}

/// One message from the server, packet by packet, read as one stream of bytes: its end is the
/// packet marked end-of-message. Each packet is read whole, so the token reader's small reads
/// cost no system calls.
struct Msg<'a, S: Read> {
    s: &'a mut S,
    buf: Vec<u8>,
    at: usize,
    last: bool,
}

impl<'a, S: Read> Msg<'a, S> {
    fn new(s: &'a mut S) -> Self {
        Msg { s, buf: Vec::new(), at: 0, last: false }
    }

    /// Whether there is more of the message, reading its next packet when this one is used up.
    fn fill(&mut self) -> std::io::Result<bool> {
        while self.at >= self.buf.len() {
            if self.last {
                return Ok(false);
            }
            let mut h = [0u8; 8];
            self.s.read_exact(&mut h)?;
            let n = u16::from_be_bytes([h[2], h[3]]) as usize;
            if n < 8 {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a TDS packet shorter than its header"));
            }
            self.last = h[1] & 0x01 != 0;
            self.buf.resize(n - 8, 0);
            self.s.read_exact(&mut self.buf)?;
            self.at = 0;
        }
        Ok(true)
    }

    /// Reads to the end of the message, so the next one starts in step.
    fn drain(&mut self) {
        while let Ok(true) = self.fill() {
            self.at = self.buf.len();
        }
    }
}

impl<S: Read> Read for Msg<'_, S> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() || !self.fill()? {
            return Ok(0);
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

// --- the little readers -----------------------------------------------------------------------

fn short(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::UnexpectedEof { "the server's answer ended too soon".into() } else { e.to_string() }
}

/// Little-endian numbers and TDS's strings from any reader.
trait Rd: Read + Sized {
    fn u8(&mut self) -> Result<u8, String> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b).map_err(short)?;
        Ok(b[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let mut b = [0u8; 2];
        self.read_exact(&mut b).map_err(short)?;
        Ok(u16::from_le_bytes(b))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b).map_err(short)?;
        Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.read_exact(&mut b).map_err(short)?;
        Ok(u64::from_le_bytes(b))
    }
    /// `n` bytes; a wrong length from the server fails here rather than asking for gigabytes.
    fn read_n(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut v = Vec::with_capacity(n.min(1 << 20));
        self.by_ref().take(n as u64).read_to_end(&mut v).map_err(short)?;
        if v.len() < n {
            return Err("the server's answer ended too soon".into());
        }
        Ok(v)
    }
    /// B_VARCHAR: a length in characters (one byte), then UTF-16.
    fn b_varchar(&mut self) -> Result<String, String> {
        let n = self.u8()? as usize;
        Ok(utf16(&self.read_n(n * 2)?))
    }
    /// US_VARCHAR: a length in characters (two bytes), then UTF-16.
    fn us_varchar(&mut self) -> Result<String, String> {
        let n = self.u16()? as usize;
        Ok(utf16(&self.read_n(n * 2)?))
    }
    /// The next token's type, or `None` at the end of the message.
    fn token(&mut self) -> Result<Option<u8>, String> {
        let mut b = [0u8; 1];
        loop {
            match self.read(&mut b) {
                Ok(0) => return Ok(None),
                Ok(_) => return Ok(Some(b[0])),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(short(e)),
            }
        }
    }
}

impl<R: Read> Rd for R {}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units)
}

fn ucs2(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(2 + b.len() * 2);
    s.push_str("0x");
    for x in b {
        s.push_str(&format!("{x:02X}"));
    }
    s
}

// --- PRELOGIN (2.2.6.5) -----------------------------------------------------------------------

/// A PRELOGIN message: each option's token, offset and length (big-endian), the terminator,
/// then the options' data in the same order.
fn prelogin(options: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let head = options.len() * 5 + 1;
    let mut out = Vec::new();
    let mut data = Vec::new();
    for (token, d) in options {
        out.push(*token);
        out.extend_from_slice(&((head + data.len()) as u16).to_be_bytes());
        out.extend_from_slice(&(d.len() as u16).to_be_bytes());
        data.extend_from_slice(d);
    }
    out.push(0xFF);
    out.extend_from_slice(&data);
    out
}

/// The options of the server's PRELOGIN answer.
fn prelogin_options(b: &[u8]) -> Result<Vec<(u8, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let Some(&token) = b.get(i) else { return Err("the server's PRELOGIN answer has no end".into()) };
        if token == 0xFF {
            return Ok(out);
        }
        let Some(h) = b.get(i + 1..i + 5) else { return Err("the server's PRELOGIN answer is cut short".into()) };
        let at = u16::from_be_bytes([h[0], h[1]]) as usize;
        let n = u16::from_be_bytes([h[2], h[3]]) as usize;
        let Some(d) = b.get(at..at + n) else { return Err("the server's PRELOGIN answer points outside itself".into()) };
        out.push((token, d.to_vec()));
        i += 5;
    }
}

// --- LOGIN7 (2.2.6.4) -------------------------------------------------------------------------

/// What LOGIN7 carries; [`login7`] lays it out.
struct Login7<'a> {
    tds_version: u32,
    packet_size: u32,
    prog_version: u32,
    pid: u32,
    connection_id: u32,
    flags1: u8,
    flags2: u8,
    type_flags: u8,
    flags3: u8,
    time_zone: i32,
    lcid: u32,
    host: &'a str,
    user: &'a str,
    password: &'a str,
    app: &'a str,
    server: &'a str,
    library: &'a str,
    language: &'a str,
    database: &'a str,
    client_id: [u8; 6],
    /// The FeatureExt block (its options and the 0xFF terminator), TDS 7.4; `None` leaves
    /// ibExtension unused, as TDS 7.2 and 7.3 have it.
    features: Option<&'a [u8]>,
}

/// The password as LOGIN7 sends it: each byte of its UTF-16 with its two halves swapped, then
/// XORed with 0xA5.
fn scramble(password: &str) -> Vec<u8> {
    ucs2(password).into_iter().map(|b| b.rotate_left(4) ^ 0xA5).collect()
}

/// The LOGIN7 record: the fixed part, offsets and lengths, then the strings (UTF-16) in the
/// order the offsets name them; an empty field points where the next one starts.
fn login7(l: &Login7) -> Vec<u8> {
    const VAR: usize = 94;
    let mut head = Vec::with_capacity(VAR);
    let mut data: Vec<u8> = Vec::new();
    head.extend_from_slice(&[0; 4]);
    head.extend_from_slice(&l.tds_version.to_le_bytes());
    head.extend_from_slice(&l.packet_size.to_le_bytes());
    head.extend_from_slice(&l.prog_version.to_le_bytes());
    head.extend_from_slice(&l.pid.to_le_bytes());
    head.extend_from_slice(&l.connection_id.to_le_bytes());
    head.extend_from_slice(&[l.flags1, l.flags2, l.type_flags, l.flags3]);
    head.extend_from_slice(&l.time_zone.to_le_bytes());
    head.extend_from_slice(&l.lcid.to_le_bytes());
    let field = |head: &mut Vec<u8>, data: &mut Vec<u8>, bytes: &[u8], count: usize| {
        head.extend_from_slice(&((VAR + data.len()) as u16).to_le_bytes());
        head.extend_from_slice(&(count as u16).to_le_bytes());
        data.extend_from_slice(bytes);
    };
    let text = |s: &str| (ucs2(s), s.encode_utf16().count());
    for s in [l.host, l.user] {
        let (b, n) = text(s);
        field(&mut head, &mut data, &b, n);
    }
    field(&mut head, &mut data, &scramble(l.password), l.password.encode_utf16().count());
    for s in [l.app, l.server] {
        let (b, n) = text(s);
        field(&mut head, &mut data, &b, n);
    }
    // ibExtension: a DWORD with the FeatureExt block's offset, filled in below.
    let ext_at = VAR + data.len();
    match l.features {
        Some(_) => field(&mut head, &mut data, &[0; 4], 4),
        None => field(&mut head, &mut data, &[], 0),
    }
    for s in [l.library, l.language, l.database] {
        let (b, n) = text(s);
        field(&mut head, &mut data, &b, n);
    }
    head.extend_from_slice(&l.client_id);
    // SSPI, the file to attach, the new password: none.
    for _ in 0..3 {
        field(&mut head, &mut data, &[], 0);
    }
    head.extend_from_slice(&0u32.to_le_bytes());
    let mut out = head;
    out.extend_from_slice(&data);
    if let Some(f) = l.features {
        let at = out.len() as u32;
        out[ext_at..ext_at + 4].copy_from_slice(&at.to_le_bytes());
        out.extend_from_slice(f);
    }
    let n = out.len() as u32;
    out[..4].copy_from_slice(&n.to_le_bytes());
    out
}

// --- requests: SQLBatch (2.2.6.7), RPC (2.2.6.6) ----------------------------------------------

/// ALL_HEADERS with the one header SQLBatch and RPC need: the transaction descriptor (0 outside
/// a transaction) and the requests outstanding (the spec asks for 0 and 1 in autocommit).
fn all_headers(tran: u64, outstanding: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(22);
    h.extend_from_slice(&22u32.to_le_bytes());
    h.extend_from_slice(&18u32.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&tran.to_le_bytes());
    h.extend_from_slice(&outstanding.to_le_bytes());
    h
}

/// The procedure an RPC calls: by name, or by the number the server knows it by
/// (10 = sp_executesql).
enum Proc<'a> {
    #[cfg_attr(not(test), allow(dead_code))]
    Name(&'a str),
    Id(u16),
}

/// One RPC parameter: its name (empty: by position), status flags, TYPE_INFO and value, as
/// they go on the wire.
struct Param {
    name: String,
    status: u8,
    type_info: Vec<u8>,
    value: Vec<u8>,
}

/// An RPC request after its ALL_HEADERS.
fn rpc(headers: Vec<u8>, proc: Proc, flags: u16, params: &[Param]) -> Vec<u8> {
    let mut b = headers;
    match proc {
        Proc::Name(n) => {
            b.extend_from_slice(&(n.encode_utf16().count() as u16).to_le_bytes());
            b.extend_from_slice(&ucs2(n));
        }
        Proc::Id(id) => {
            b.extend_from_slice(&0xFFFFu16.to_le_bytes());
            b.extend_from_slice(&id.to_le_bytes());
        }
    }
    b.extend_from_slice(&flags.to_le_bytes());
    for p in params {
        b.push(p.name.encode_utf16().count() as u8);
        b.extend_from_slice(&ucs2(&p.name));
        b.push(p.status);
        b.extend_from_slice(&p.type_info);
        b.extend_from_slice(&p.value);
    }
    b
}

/// An NVARCHAR parameter: nvarchar(4000) when it fits, else nvarchar(max) sent PLP (one chunk);
/// `None` is NULL. Also says which of the two it is, for sp_executesql's definitions.
fn nvarchar(name: &str, value: Option<&str>, collation: [u8; 5]) -> (Param, bool) {
    let bytes = value.map(ucs2);
    let max = bytes.as_ref().is_some_and(|b| b.len() > 8000);
    let mut type_info = vec![NVARCHAR];
    type_info.extend_from_slice(&(if max { 0xFFFFu16 } else { 8000 }).to_le_bytes());
    type_info.extend_from_slice(&collation);
    let mut v = Vec::new();
    match (bytes, max) {
        (None, _) => v.extend_from_slice(&0xFFFFu16.to_le_bytes()),
        (Some(b), false) => {
            v.extend_from_slice(&(b.len() as u16).to_le_bytes());
            v.extend_from_slice(&b);
        }
        (Some(b), true) => {
            v.extend_from_slice(&(b.len() as u64).to_le_bytes());
            v.extend_from_slice(&(b.len() as u32).to_le_bytes());
            v.extend_from_slice(&b);
            v.extend_from_slice(&0u32.to_le_bytes());
        }
    }
    (Param { name: name.to_string(), status: 0, type_info, value: v }, max)
}

/// sp_executesql's parameters: the statement, the definitions `@P1 nvarchar(4000), ...`, then
/// each value as NVARCHAR (the server converts it to what the statement needs).
fn executesql(text: &str, values: &[Option<&str>], collation: [u8; 5]) -> Vec<Param> {
    let mut defs = Vec::new();
    let mut vals = Vec::new();
    for (i, v) in values.iter().enumerate() {
        let (p, max) = nvarchar(&format!("@P{}", i + 1), *v, collation);
        defs.push(format!("@P{} nvarchar({})", i + 1, if max { "max" } else { "4000" }));
        vals.push(p);
    }
    let mut out = vec![nvarchar("", Some(text), collation).0];
    if !values.is_empty() {
        out.push(nvarchar("", Some(&defs.join(", ")), collation).0);
    }
    out.extend(vals);
    out
}

// --- collations and code pages (2.2.5.1.2) ----------------------------------------------------

/// The code page of a collation's `char` data: UTF-8 when its fUTF8 bit is set; a SQL sort
/// order's (SortId) own code page; else the Windows code page of its locale (LCID).
fn code_page(c: &[u8]) -> u16 {
    if c.len() < 5 {
        return 1252;
    }
    let info = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    if info & (1 << 26) != 0 {
        return 65001;
    }
    match c[4] {
        0 => lcid_code_page(info & 0xF_FFFF),
        30..=34 => 437,
        50..=54 | 183..=186 | 210..=217 => 1252,
        40..=61 => 850,
        80..=98 => 1250,
        104..=108 => 1251,
        112..=124 => 1253,
        128..=130 => 1254,
        136..=138 => 1255,
        144..=146 => 1256,
        152..=160 => 1257,
        _ => 1252,
    }
}

/// A locale's ANSI code page, by its primary language (and for Chinese its region).
fn lcid_code_page(lcid: u32) -> u16 {
    match lcid & 0x3FF {
        0x1E => 874,
        0x11 => 932,
        0x04 => match lcid {
            0x0404 | 0x0C04 | 0x1404 => 950,
            _ => 936,
        },
        0x12 => 949,
        0x2A => 1258,
        0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24 => 1250,
        0x02 | 0x19 | 0x22 | 0x23 | 0x2F | 0x3F | 0x40 | 0x44 | 0x50 => 1251,
        0x08 => 1253,
        0x1F | 0x2C | 0x43 => 1254,
        0x0D => 1255,
        0x01 | 0x20 | 0x29 => 1256,
        0x25..=0x27 => 1257,
        _ => 1252,
    }
}

/// Windows-1252's 0x80-0x9F (0 where it has no character); the rest is Latin-1.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, //
    0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// `char` data in code page `cp` as text.
fn decode(cp: u16, b: &[u8]) -> String {
    match cp {
        65001 => String::from_utf8_lossy(b).into_owned(),
        874 => b
            .iter()
            .map(|&x| match x {
                0..=0x7F => x as char,
                0x80 => '\u{20AC}',
                0x85 => '\u{2026}',
                0x91 => '\u{2018}',
                0x92 => '\u{2019}',
                0x93 => '\u{201C}',
                0x94 => '\u{201D}',
                0x95 => '\u{2022}',
                0x96 => '\u{2013}',
                0x97 => '\u{2014}',
                0xA0 => '\u{A0}',
                0xA1..=0xDA | 0xDF..=0xFB => char::from_u32(0x0E01 + (x - 0xA1) as u32).unwrap_or('\u{FFFD}'),
                _ => '\u{FFFD}',
            })
            .collect(),
        1252 => b
            .iter()
            .map(|&x| match x {
                0x80..=0x9F => char::from_u32(CP1252_HIGH[(x - 0x80) as usize] as u32).filter(|c| *c != '\0').unwrap_or('\u{FFFD}'),
                _ => x as char,
            })
            .collect(),
        _ => b.iter().map(|&x| if x < 0x80 { x as char } else { '\u{FFFD}' }).collect(),
    }
}

// --- column types (2.2.5.4) and their values as text (2.2.5.5) --------------------------------

const NULLTYPE: u8 = 0x1F;
const INT1: u8 = 0x30;
const BIT: u8 = 0x32;
const INT2: u8 = 0x34;
const INT4: u8 = 0x38;
const DATETIM4: u8 = 0x3A;
const FLT4: u8 = 0x3B;
const MONEY: u8 = 0x3C;
const DATETIME: u8 = 0x3D;
const FLT8: u8 = 0x3E;
const MONEY4: u8 = 0x7A;
const INT8: u8 = 0x7F;
const GUID: u8 = 0x24;
const INTN: u8 = 0x26;
const DECIMAL: u8 = 0x37;
const NUMERIC: u8 = 0x3F;
const BITN: u8 = 0x68;
const DECIMALN: u8 = 0x6A;
const NUMERICN: u8 = 0x6C;
const FLTN: u8 = 0x6D;
const MONEYN: u8 = 0x6E;
const DATETIMN: u8 = 0x6F;
const DATEN: u8 = 0x28;
const TIMEN: u8 = 0x29;
const DATETIME2N: u8 = 0x2A;
const DATETIMEOFFSETN: u8 = 0x2B;
const CHAR: u8 = 0x2F;
const VARCHAR: u8 = 0x27;
const BINARY: u8 = 0x2D;
const VARBINARY: u8 = 0x25;
const BIGVARBIN: u8 = 0xA5;
const BIGVARCHR: u8 = 0xA7;
const BIGBINARY: u8 = 0xAD;
const BIGCHAR: u8 = 0xAF;
const NVARCHAR: u8 = 0xE7;
const NCHAR: u8 = 0xEF;
const XML: u8 = 0xF1;
const UDT: u8 = 0xF0;
const JSON: u8 = 0xF4;
const TEXT: u8 = 0x23;
const IMAGE: u8 = 0x22;
const NTEXT: u8 = 0x63;
const SSVARIANT: u8 = 0x62;

/// A column's type as far as reading its values needs: the type, its scale, its code page, and
/// whether its values come in PLP chunks (the MAX types, XML).
#[derive(Clone, Debug, Default, PartialEq)]
struct Ty {
    t: u8,
    scale: u8,
    cp: u16,
    plp: bool,
}

fn fixed_len(t: u8) -> Option<usize> {
    Some(match t {
        NULLTYPE => 0,
        INT1 | BIT => 1,
        INT2 => 2,
        INT4 | DATETIM4 | FLT4 | MONEY4 => 4,
        MONEY | DATETIME | FLT8 | INT8 => 8,
        _ => return None,
    })
}

/// TYPE_INFO (2.2.5.6).
fn type_info<R: Read>(r: &mut R) -> Result<Ty, String> {
    let t = r.u8()?;
    let mut ty = Ty { t, ..Default::default() };
    let collation = |r: &mut R| -> Result<u16, String> { Ok(code_page(&r.read_n(5)?)) };
    match t {
        _ if fixed_len(t).is_some() => {}
        GUID | INTN | BITN | FLTN | MONEYN | DATETIMN | BINARY | VARBINARY => {
            r.u8()?;
        }
        CHAR | VARCHAR => {
            r.u8()?;
            ty.cp = collation(r)?;
        }
        DECIMAL | NUMERIC | DECIMALN | NUMERICN => {
            r.u8()?;
            r.u8()?;
            ty.scale = r.u8()?;
        }
        DATEN => {}
        TIMEN | DATETIME2N | DATETIMEOFFSETN => ty.scale = r.u8()?,
        BIGVARBIN | BIGBINARY => ty.plp = r.u16()? == 0xFFFF,
        BIGVARCHR | BIGCHAR | NVARCHAR | NCHAR => {
            ty.plp = r.u16()? == 0xFFFF;
            ty.cp = collation(r)?;
        }
        IMAGE | SSVARIANT => {
            r.u32()?;
        }
        TEXT | NTEXT => {
            r.u32()?;
            ty.cp = collation(r)?;
        }
        XML => {
            if r.u8()? != 0 {
                r.b_varchar()?;
                r.b_varchar()?;
                r.us_varchar()?;
            }
            ty.plp = true;
        }
        UDT => {
            r.u16()?;
            r.b_varchar()?;
            r.b_varchar()?;
            r.b_varchar()?;
            r.us_varchar()?;
            ty.plp = true;
        }
        JSON => ty.plp = true,
        _ => return Err(format!("a column type Phai does not know yet (0x{t:02X})")),
    }
    Ok(ty)
}

/// A PLP value (2.2.5.2.3): its total length (all ones: NULL), then chunks, each with its
/// length, until an empty one. Chunks may cross packets; the message reader joins them.
fn plp<R: Read>(r: &mut R) -> Result<Option<Vec<u8>>, String> {
    let total = r.u64()?;
    if total == u64::MAX {
        return Ok(None);
    }
    let mut v = Vec::with_capacity(if total == u64::MAX - 1 { 0 } else { total.min(1 << 24) as usize });
    loop {
        let n = r.u32()? as usize;
        if n == 0 {
            return Ok(Some(v));
        }
        v.extend_from_slice(&r.read_n(n)?);
    }
}

/// One value's bytes as the row carries them, without its length; `None` for NULL.
fn read_value<R: Read>(r: &mut R, ty: &Ty) -> Result<Option<Vec<u8>>, String> {
    if let Some(n) = fixed_len(ty.t) {
        return Ok(if ty.t == NULLTYPE { None } else { Some(r.read_n(n)?) });
    }
    if ty.plp {
        return plp(r);
    }
    match ty.t {
        BIGVARBIN | BIGBINARY | BIGVARCHR | BIGCHAR | NVARCHAR | NCHAR => {
            let n = r.u16()?;
            if n == 0xFFFF { Ok(None) } else { Ok(Some(r.read_n(n as usize)?)) }
        }
        IMAGE | TEXT | NTEXT => {
            // A text pointer (none: NULL), the timestamp, then the data with its length.
            let p = r.u8()? as usize;
            if p == 0 {
                return Ok(None);
            }
            r.read_n(p + 8)?;
            let n = r.u32()? as usize;
            Ok(Some(r.read_n(n)?))
        }
        SSVARIANT => {
            let n = r.u32()? as usize;
            if n == 0 { Ok(None) } else { Ok(Some(r.read_n(n)?)) }
        }
        _ => {
            let n = r.u8()? as usize;
            if n == 0 { Ok(None) } else { Ok(Some(r.read_n(n)?)) }
        }
    }
}

/// Up to 8 bytes, little-endian, as an unsigned number.
fn uint(d: &[u8]) -> u64 {
    d.iter().take(8).rev().fold(0u64, |a, &b| (a << 8) | b as u64)
}

/// A float as SQL Server's tools show it: plainly, or with an exponent when very big or small.
fn float(v: f64, single: bool) -> String {
    let a = v.abs();
    if v != 0.0 && v.is_finite() && !(1e-5..1e16).contains(&a) {
        let s = if single { format!("{:E}", v as f32) } else { format!("{v:E}") };
        match s.split_once('E') {
            Some((m, e)) if e.starts_with('-') => format!("{m}E{e}"),
            Some((m, e)) => format!("{m}E+{e}"),
            None => s,
        }
    } else if single {
        format!("{}", v as f32)
    } else {
        format!("{v}")
    }
}

/// An integer of `scale` decimal places, written out.
fn scaled(negative: bool, mag: u128, scale: u32) -> String {
    let digits = mag.to_string();
    let s = if scale == 0 {
        digits
    } else {
        let d = format!("{:0>w$}", digits, w = scale as usize + 1);
        let (i, f) = d.split_at(d.len() - scale as usize);
        format!("{i}.{f}")
    };
    if negative && mag != 0 { format!("-{s}") } else { s }
}

fn money(d: &[u8]) -> String {
    let v: i64 = match d.len() {
        4 => i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as i64,
        8 => ((i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as i64) << 32) | u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as i64,
        _ => return hex(d),
    };
    scaled(v < 0, v.unsigned_abs() as u128, 4)
}

/// The civil date `z` days after 1970-01-01 (proleptic Gregorian, as SQL Server's `date` is).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Days from 1970-01-01 back to 0001-01-01, and back to 1900-01-01.
const DAY0001: i64 = -719_162;
const DAY1900: i64 = -25_567;

fn ymd(days_since_1970: i64) -> String {
    let (y, m, d) = civil(days_since_1970);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A time of day from `units` of 10^-scale seconds: `hh:mm:ss`, with the fraction to `scale`
/// places.
fn hms(units: u64, scale: u8) -> String {
    let scale = scale.min(7);
    let p = 10u64.pow(scale as u32);
    let secs = units / p;
    let base = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if scale == 0 { base } else { format!("{base}.{:0w$}", units % p, w = scale as usize) }
}

/// DATETIME (days since 1900-01-01, 1/300 s ticks) and SMALLDATETIME (days, minutes).
fn datetime(d: &[u8]) -> String {
    match d.len() {
        8 => {
            let days = i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as i64;
            let ticks = u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as u64;
            let ms = (ticks * 1000 + 150) / 300;
            format!("{} {}.{:03}", ymd(DAY1900 + days), hms(ms / 1000, 0), ms % 1000)
        }
        4 => {
            let days = u16::from_le_bytes([d[0], d[1]]) as i64;
            let mins = u16::from_le_bytes([d[2], d[3]]) as u64;
            format!("{} {}", ymd(DAY1900 + days), hms(mins * 60, 0))
        }
        _ => hex(d),
    }
}

/// DATETIMEOFFSET: the time and date in UTC, then the offset in minutes; shown in its own zone.
fn datetimeoffset(d: &[u8], scale: u8) -> String {
    if d.len() < 6 {
        return hex(d);
    }
    let n = d.len();
    let p = 10i128.pow(scale.min(7) as u32);
    let offset = i16::from_le_bytes([d[n - 2], d[n - 1]]) as i128;
    let days = uint(&d[n - 5..n - 2]) as i128;
    let t = uint(&d[..n - 5]) as i128;
    let day = 86_400 * p;
    let local = days * day + t + offset * 60 * p;
    let (ld, lt) = (local.div_euclid(day), local.rem_euclid(day));
    let sign = if offset < 0 { '-' } else { '+' };
    let o = offset.unsigned_abs();
    format!("{} {} {sign}{:02}:{:02}", ymd(DAY0001 + ld as i64), hms(lt as u64, scale), o / 60, o % 60)
}

/// A uniqueidentifier as SQL Server prints it: its first three groups little-endian.
fn guid(d: &[u8]) -> String {
    if d.len() != 16 {
        return hex(d);
    }
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        u16::from_le_bytes([d[4], d[5]]),
        u16::from_le_bytes([d[6], d[7]]),
        d[8],
        d[9],
        d[10],
        d[11],
        d[12],
        d[13],
        d[14],
        d[15]
    )
}

/// A sql_variant's base value (2.2.5.5.4): its type, its properties, then the value.
fn variant(d: &[u8]) -> String {
    if d.len() < 2 || d.len() < 2 + d[1] as usize {
        return hex(d);
    }
    let (t, props, v) = (d[0], &d[2..2 + d[1] as usize], &d[2 + d[1] as usize..]);
    let mut ty = Ty { t, ..Default::default() };
    match t {
        DECIMALN | NUMERICN => ty.scale = props.get(1).copied().unwrap_or(0),
        TIMEN | DATETIME2N | DATETIMEOFFSETN => ty.scale = props.first().copied().unwrap_or(0),
        BIGVARCHR | BIGCHAR => ty.cp = code_page(props),
        _ => {}
    }
    text(&ty, v)
}

/// A value as text, as SQL Server's own tools show it.
fn text(ty: &Ty, d: &[u8]) -> String {
    match ty.t {
        INT1 | INT2 | INT4 | INT8 | INTN => match d.len() {
            1 => d[0].to_string(),
            2 => i16::from_le_bytes([d[0], d[1]]).to_string(),
            4 => i32::from_le_bytes([d[0], d[1], d[2], d[3]]).to_string(),
            8 => (uint(d) as i64).to_string(),
            _ => hex(d),
        },
        BIT | BITN => if d.iter().any(|b| *b != 0) { "1" } else { "0" }.into(),
        FLT4 | FLT8 | FLTN => match d.len() {
            4 => float(f32::from_le_bytes([d[0], d[1], d[2], d[3]]) as f64, true),
            8 => float(f64::from_bits(uint(d)), false),
            _ => hex(d),
        },
        MONEY | MONEY4 | MONEYN => money(d),
        DATETIME | DATETIM4 | DATETIMN => datetime(d),
        DECIMAL | NUMERIC | DECIMALN | NUMERICN => match d.split_first() {
            Some((sign, mag)) if mag.len() <= 16 => scaled(*sign == 0, mag.iter().rev().fold(0u128, |a, &b| (a << 8) | b as u128), ty.scale as u32),
            _ => hex(d),
        },
        GUID => guid(d),
        DATEN if d.len() == 3 => ymd(DAY0001 + uint(d) as i64),
        TIMEN if (3..=5).contains(&d.len()) => hms(uint(d), ty.scale),
        DATETIME2N if d.len() >= 6 => {
            let n = d.len();
            format!("{} {}", ymd(DAY0001 + uint(&d[n - 3..]) as i64), hms(uint(&d[..n - 3]), ty.scale))
        }
        DATETIMEOFFSETN => datetimeoffset(d, ty.scale),
        BIGVARCHR | BIGCHAR | CHAR | VARCHAR | TEXT => decode(ty.cp, d),
        NVARCHAR | NCHAR | NTEXT | XML => utf16(d),
        JSON => String::from_utf8_lossy(d).into_owned(),
        SSVARIANT => variant(d),
        _ => hex(d),
    }
}

// --- the token stream (2.2.7) -----------------------------------------------------------------

/// What the connection learns from the server's tokens.
#[derive(Debug, Default)]
struct Session {
    /// The packet size in use.
    packet: usize,
    /// The transaction under way (ENVCHANGE 8), 0 outside one.
    tran: u64,
    /// The database's collation (ENVCHANGE 7), given to the values sent.
    collation: [u8; 5],
    database: String,
    /// LOGINACK: TDS version, the server program's name and version.
    login: Option<(u32, String, String)>,
}

/// A row's values, the column types given.
fn row<R: Read>(r: &mut R, cols: &[Ty], nbc: bool) -> Result<Vec<Option<String>>, String> {
    let nulls = if nbc { r.read_n(cols.len().div_ceil(8))? } else { Vec::new() };
    let mut out = Vec::with_capacity(cols.len());
    for (i, ty) in cols.iter().enumerate() {
        if nbc && nulls[i / 8] & (1 << (i % 8)) != 0 {
            out.push(None);
            continue;
        }
        out.push(read_value(r, ty)?.map(|v| text(ty, &v)));
    }
    Ok(out)
}

/// An ERROR or INFO token's body as SSMS words it: `Msg 208, Level 16, State 1, Line 1: ...`.
fn message(b: &[u8]) -> Result<String, String> {
    let mut r = b;
    let number = r.u32()? as i32;
    let state = r.u8()?;
    let class = r.u8()?;
    let text = r.us_varchar()?;
    let _server = r.b_varchar()?;
    let procedure = r.b_varchar()?;
    let line = r.u32()?;
    let at = if procedure.is_empty() { String::new() } else { format!(", Procedure {procedure}") };
    Ok(format!("Msg {number}, Level {class}, State {state}{at}, Line {line}: {text}"))
}

/// ENVCHANGE: what the connection must follow (database, packet size, collation, transaction).
fn envchange(b: &[u8], st: &mut Session) -> Result<(), String> {
    let mut r = b;
    match r.u8()? {
        1 => st.database = r.b_varchar()?,
        4 => {
            if let Ok(n) = r.b_varchar()?.parse::<usize>() {
                st.packet = n.clamp(512, 32767);
            }
        }
        7 => {
            if r.u8()? == 5 {
                st.collation.copy_from_slice(&r.read_n(5)?);
            }
        }
        8 => {
            let n = r.u8()? as usize;
            st.tran = uint(&r.read_n(n)?);
        }
        9 | 10 | 17 => st.tran = 0,
        _ => {}
    }
    Ok(())
}

/// Reads one message of tokens: each result with its rows (at most `max`, and whether more
/// came), and a statement's count of changed rows as a result of its own. ERROR tokens are
/// gathered and the first is returned once the message has been read through.
fn tokens<R: Read>(r: &mut R, st: &mut Session, max: usize) -> Result<Vec<(Result1, bool)>, String> {
    let mut out: Vec<(Result1, bool)> = Vec::new();
    let mut cols: Vec<Ty> = Vec::new();
    let mut cur: Option<(Result1, bool)> = None;
    let mut failed: Option<String> = None;
    while let Some(t) = r.token()? {
        match t {
            // COLMETADATA
            0x81 => {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                let n = r.u16()?;
                cols.clear();
                let mut names = Vec::new();
                if n != 0xFFFF {
                    for _ in 0..n {
                        r.u32()?;
                        r.u16()?;
                        let ty = type_info(r)?;
                        if matches!(ty.t, TEXT | NTEXT | IMAGE) {
                            for _ in 0..r.u8()? {
                                r.us_varchar()?;
                            }
                        }
                        names.push(r.b_varchar()?);
                        cols.push(ty);
                    }
                }
                cur = Some((Result1 { columns: names, ..Default::default() }, false));
            }
            // ROW, NBCROW
            0xD1 | 0xD2 => {
                let values = row(r, &cols, t == 0xD2)?;
                if let Some((res, cut)) = cur.as_mut() {
                    if res.rows.len() < max {
                        res.rows.push(values);
                    } else {
                        *cut = true;
                    }
                }
            }
            // DONE, DONEPROC, DONEINPROC: a result ends; a statement's count is a result of its
            // own (a procedure's own DONEPROC repeats its last statement's, so it is not).
            0xFD..=0xFF => {
                let status = r.u16()?;
                r.u16()?;
                let count = r.u64()?;
                if let Some(c) = cur.take() {
                    out.push(c);
                } else if status & 0x10 != 0 && t != 0xFE {
                    out.push((Result1 { affected: count, ..Default::default() }, false));
                }
                if status & 0x100 != 0 && failed.is_none() {
                    failed = Some("the server stopped the statement with a severe error".into());
                }
            }
            // ERROR, INFO
            0xAA | 0xAB => {
                let n = r.u16()? as usize;
                let m = message(&r.read_n(n)?)?;
                if t == 0xAA && failed.is_none() {
                    failed = Some(m);
                }
            }
            // ENVCHANGE
            0xE3 => {
                let n = r.u16()? as usize;
                envchange(&r.read_n(n)?, st)?;
            }
            // LOGINACK: the interface, TDS version, the program's name and version.
            0xAD => {
                let n = r.u16()? as usize;
                let b = r.read_n(n)?;
                let mut s = &b[..];
                s.u8()?;
                let v = s.read_n(4)?;
                let name = s.b_varchar()?.trim_end_matches('\0').to_string();
                let p = s.read_n(4)?;
                let version = format!("{}.{}.{}", p[0], p[1], u16::from_be_bytes([p[2], p[3]]));
                st.login = Some((u32::from_be_bytes([v[0], v[1], v[2], v[3]]), name, version));
            }
            // FEATUREEXTACK: each feature's id and data, to the terminator.
            0xAE => loop {
                let id = r.u8()?;
                if id == 0xFF {
                    break;
                }
                let n = r.u32()? as usize;
                r.read_n(n)?;
            },
            // RETURNSTATUS
            0x79 => {
                r.u32()?;
            }
            // RETURNVALUE: ordinal, name, status, user type, flags, type, value.
            0xAC => {
                r.u16()?;
                r.b_varchar()?;
                r.u8()?;
                r.u32()?;
                r.u16()?;
                let ty = type_info(r)?;
                read_value(r, &ty)?;
            }
            // ORDER, COLINFO, TABNAME, SSPI: skipped by their length.
            0xA9 | 0xA5 | 0xA4 | 0xED => {
                let n = r.u16()? as usize;
                r.read_n(n)?;
            }
            // SESSIONSTATE, FEDAUTHINFO
            0xE4 | 0xEE => {
                let n = r.u32()? as usize;
                r.read_n(n)?;
            }
            _ => return Err(format!("a token Phai does not know (0x{t:02X}) in the server's answer")),
        }
    }
    if let Some(c) = cur.take() {
        out.push(c);
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

// --- the stream: TCP, or TLS as TDS carries it -------------------------------------------------

/// What TLS runs over: during the handshake its records travel inside PRELOGIN packets (written
/// as packets, read with their headers taken off); after it, straight on the socket. With the
/// socket taken away (login-only encryption ends), writes go nowhere.
#[derive(Debug)]
struct Tunnel {
    tcp: Option<Socket>,
    handshake: bool,
    inbuf: Vec<u8>,
    at: usize,
}

impl Read for Tunnel {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let Some(tcp) = self.tcp.as_mut() else { return Err(std::io::ErrorKind::NotConnected.into()) };
        if !self.handshake {
            return tcp.read(b);
        }
        while self.at >= self.inbuf.len() {
            let mut h = [0u8; 8];
            tcp.read_exact(&mut h)?;
            let n = u16::from_be_bytes([h[2], h[3]]) as usize;
            if n < 8 {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a TDS packet shorter than its header"));
            }
            self.inbuf.resize(n - 8, 0);
            tcp.read_exact(&mut self.inbuf)?;
            self.at = 0;
        }
        let n = b.len().min(self.inbuf.len() - self.at);
        b[..n].copy_from_slice(&self.inbuf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Write for Tunnel {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let Some(tcp) = self.tcp.as_mut() else { return Ok(b.len()) };
        if self.handshake {
            let mut id = 1;
            tcp.write_all(&packets(PT_PRELOGIN, b, PACKET, &mut id))?;
            return Ok(b.len());
        }
        tcp.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self.tcp.as_mut() {
            Some(t) => t.flush(),
            None => Ok(()),
        }
    }
}

enum Stream {
    Plain(Socket),
    Tls(Box<crate::tls::TlsStream<Tunnel>>),
    /// A test's server: what it answers, and what was sent to it.
    #[cfg(test)]
    Mem(std::io::Cursor<Vec<u8>>, Vec<u8>),
    Gone,
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
            #[cfg(test)]
            Stream::Mem(r, _) => r.read(b),
            Stream::Gone => Err(std::io::ErrorKind::NotConnected.into()),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            Stream::Tls(s) => s.write(b),
            #[cfg(test)]
            Stream::Mem(_, w) => w.write(b),
            Stream::Gone => Err(std::io::ErrorKind::NotConnected.into()),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
            #[cfg(test)]
            Stream::Mem(..) => Ok(()),
            Stream::Gone => Ok(()),
        }
    }
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// A name in brackets, `]` doubled: T-SQL's own quoting, whatever QUOTED_IDENTIFIER is.
fn bracket(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// `schema.table` (or a table of dbo) as a statement names it.
fn table_ref(table: &str) -> String {
    match table.split_once('.') {
        Some((s, t)) => format!("{}.{}", bracket(s), bracket(t)),
        None => bracket(table),
    }
}

/// A column's type as it is written in CREATE TABLE: nvarchar(100), nvarchar(max),
/// decimal(10,2), datetime2(7), int.
fn readable_type(ty: &str, len: &str, precision: &str, scale: &str, time_precision: &str) -> String {
    match ty {
        "char" | "varchar" | "nchar" | "nvarchar" | "binary" | "varbinary" => match len {
            "-1" => format!("{ty}(max)"),
            "" => ty.to_string(),
            n => format!("{ty}({n})"),
        },
        "decimal" | "numeric" if !precision.is_empty() => format!("{ty}({precision},{})", if scale.is_empty() { "0" } else { scale }),
        "time" | "datetime2" | "datetimeoffset" if !time_precision.is_empty() => format!("{ty}({time_precision})"),
        _ => ty.to_string(),
    }
}

/// SHOWPLAN_TEXT's lines as (depth, step): a statement's own line is depth 0; a step's `|--`
/// stands 5 places further in at each level, the first at 2.
fn plan_lines(lines: &[String]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for l in lines {
        match l.find("|--") {
            Some(i) => out.push(((i + 3) / 5, l[i + 3..].trim().to_string())),
            None => {
                let t = l.split_whitespace().collect::<Vec<_>>().join(" ");
                if !t.is_empty() {
                    out.push((0, t));
                }
            }
        }
    }
    out
}

/// One connection to the server, open until dropped.
pub struct Conn {
    s: Stream,
    st: Session,
    /// The server's version, as it says it.
    pub server_version: String,
}

impl Conn {
    fn with(s: Stream) -> Conn {
        Conn { s, st: Session { packet: PACKET, ..Default::default() }, server_version: String::new() }
    }

    fn send(&mut self, ty: u8, payload: &[u8]) -> Result<(), String> {
        let mut id = 1;
        let b = packets(ty, payload, self.st.packet, &mut id);
        self.s.write_all(&b).map_err(io)?;
        self.s.flush().map_err(io)
    }

    /// The server's answer, read to its end.
    fn results(&mut self, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut m = Msg::new(&mut self.s);
        let r = tokens(&mut m, &mut self.st, max);
        m.drain();
        r
    }

    /// Connects and logs in. `l.database`: the database to start in, `master` when empty.
    pub fn connect(l: &Login) -> Result<Conn, String> {
        let tcp = crate::net::dial(l.host, l.port, Duration::from_secs(6), l.ssh.as_ref()).map_err(io)?;
        tcp.set_read_timeout(Some(Duration::from_secs(60))).map_err(io)?;
        let _ = tcp.set_nodelay(true);
        let mut c = Conn::with(Stream::Plain(tcp));

        // PRELOGIN: our version, encryption wanted (ON) or available (OFF), the default
        // instance, our thread, no MARS.
        let want = if l.ssl { ENCRYPT_ON } else { ENCRYPT_OFF };
        let pre = prelogin(&[(0, vec![1, 0, 0, 0, 0, 0]), (1, vec![want]), (2, vec![0]), (3, std::process::id().to_le_bytes().to_vec()), (4, vec![0])]);
        c.send(PT_PRELOGIN, &pre)?;
        let mut answer = Vec::new();
        Msg::new(&mut c.s).read_to_end(&mut answer).map_err(short)?;
        let options = prelogin_options(&answer)?;
        let get = |t: u8| options.iter().find(|o| o.0 == t).map(|o| o.1.clone()).unwrap_or_default();
        if get(2).first() == Some(&1) {
            return Err("the server is not the default instance this port was expected to have".into());
        }
        let (tls, full) = match (want, get(1).first().copied().unwrap_or(ENCRYPT_NOT_SUP)) {
            (_, ENCRYPT_ON | ENCRYPT_REQ) => (true, true),
            (ENCRYPT_OFF, ENCRYPT_OFF) => (true, false),
            (ENCRYPT_OFF, _) => (false, false),
            _ => return Err("the server does not offer encryption: untick Encrypt the connection, or turn encryption on at the server".into()),
        };
        let v = get(0);
        if v.len() >= 4 {
            c.server_version = format!("{}.{}.{}", v[0], v[1], u16::from_be_bytes([v[2], v[3]]));
        }

        // TLS, its handshake inside PRELOGIN packets. The certificate is checked only when
        // encryption was asked for and the certificate is not to be trusted as it is.
        if tls {
            let verify = l.ssl && !l.trust_cert;
            let Stream::Plain(tcp) = std::mem::replace(&mut c.s, Stream::Gone) else { return Err("TLS twice".into()) };
            let mut t = crate::tls::connect(l.host, Tunnel { tcp: Some(tcp), handshake: true, inbuf: Vec::new(), at: 0 }, !verify, true).map_err(|e| format!("TLS: {e}"))?;
            t.get_mut().handshake = false;
            c.s = Stream::Tls(Box::new(t));
        }

        let host: String = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "phai".into()).chars().take(128).collect();
        let database = if l.database.is_empty() { "master" } else { l.database };
        // FeatureExt: UTF8_SUPPORT, so UTF-8 collations' text comes marked as such.
        let features = [0x0A, 1, 0, 0, 0, 1, 0xFF];
        let login = login7(&Login7 {
            tds_version: TDS74,
            packet_size: PACKET as u32,
            prog_version: 0x0100_0000,
            pid: std::process::id(),
            connection_id: 0,
            // USE and language changes told, the database must open; ODBC's session settings
            // (ANSI_DEFAULTS, no implicit transactions, TEXTSIZE unlimited); FeatureExt used.
            flags1: 0xE0,
            flags2: 0x03,
            type_flags: 0,
            flags3: 0x10,
            time_zone: 0,
            lcid: 0x0409,
            host: &host,
            user: l.user,
            password: l.password,
            app: "Phai Studio",
            server: l.host,
            library: "Phai",
            language: "us_english",
            database,
            client_id: [0; 6],
            features: Some(&features),
        });
        c.send(PT_LOGIN7, &login)?;
        // Login-only encryption: the rest goes in the clear on the same socket.
        if tls && !full {
            if let Stream::Tls(t) = &mut c.s {
                let tcp = t.get_mut().tcp.take();
                c.s = match tcp {
                    Some(tcp) => Stream::Plain(tcp),
                    None => Stream::Gone,
                };
            }
        }
        c.results(0)?;
        let Some((_, _, version)) = c.st.login.clone() else { return Err("the server did not acknowledge the login".into()) };
        if version != "0.0.0" {
            c.server_version = version;
        }
        c.query("SET QUOTED_IDENTIFIER ON; SET ANSI_NULLS ON; SET ANSI_WARNINGS ON; SET ANSI_PADDING ON; SET CONCAT_NULL_YIELDS_NULL ON", 0)?;
        Ok(c)
    }

    /// Runs `text` (T-SQL, a batch); every result in order, each with whether rows past `max` were cut.
    pub fn query(&mut self, text: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut p = all_headers(self.st.tran, 1);
        p.extend_from_slice(&ucs2(text));
        self.send(PT_BATCH, &p)?;
        self.results(max)
    }

    /// One statement with value marks (`@P1`, `@P2`... run through sp_executesql), `params` kept apart from it (`None` is NULL).
    pub fn execute(&mut self, text: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let req = rpc(all_headers(self.st.tran, 1), Proc::Id(10), 0, &executesql(text, params, self.st.collation));
        self.send(PT_RPC, &req)?;
        let mut all = self.results(max)?;
        if all.is_empty() {
            return Ok(Default::default());
        }
        let at = all.iter().rposition(|r| !r.0.columns.is_empty()).unwrap_or(all.len() - 1);
        Ok(all.swap_remove(at))
    }

    /// Every row of `sql` with its values, NULL as empty.
    fn strings(&mut self, sql: &str, params: &[Option<&str>]) -> Result<Vec<Vec<String>>, String> {
        let (r, _) = self.execute(sql, params, usize::MAX)?;
        Ok(r.rows.into_iter().map(|row| row.into_iter().map(Option::unwrap_or_default).collect()).collect())
    }

    /// Moves to `database` when it is not the one the connection is in.
    fn use_db(&mut self, database: &str) -> Result<(), String> {
        if !database.is_empty() && !database.eq_ignore_ascii_case(&self.st.database) {
            self.query(&format!("USE {}", bracket(database)), 0)?;
        }
        Ok(())
    }

    /// The databases the user may see, the server's own left out.
    pub fn databases(&mut self) -> Result<Vec<String>, String> {
        let rows = self.strings("SELECT name FROM sys.databases WHERE database_id > 4 AND HAS_DBACCESS(name) = 1 ORDER BY name", &[])?;
        Ok(rows.into_iter().filter_map(|r| r.into_iter().next()).collect())
    }

    /// The tables and views of a database, `schema.table` outside `dbo`: name, and whether it is a view.
    pub fn tables(&mut self, database: &str) -> Result<Vec<(String, bool)>, String> {
        self.use_db(database)?;
        let rows = self.strings(
            "SELECT s.name, o.name, o.type FROM sys.objects o JOIN sys.schemas s ON s.schema_id = o.schema_id \
             WHERE o.type IN ('U', 'V') AND o.is_ms_shipped = 0 ORDER BY s.name, o.name",
            &[],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let name = if r[0] == "dbo" { r[1].clone() } else { format!("{}.{}", r[0], r[1]) };
                (name, r[2].trim() == "V")
            })
            .collect())
    }

    /// A table's columns, `PRI` for the primary key's.
    pub fn columns(&mut self, database: &str, table: &str) -> Result<Vec<Column>, String> {
        self.use_db(database)?;
        let (schema, name) = table.split_once('.').unwrap_or(("dbo", table));
        let sql = "SELECT c.COLUMN_NAME, c.DATA_TYPE, c.CHARACTER_MAXIMUM_LENGTH, c.NUMERIC_PRECISION, c.NUMERIC_SCALE, c.DATETIME_PRECISION, c.IS_NULLABLE, \
                   CASE WHEN EXISTS (SELECT 1 FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE k \
                   ON k.CONSTRAINT_NAME = tc.CONSTRAINT_NAME AND k.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA \
                   WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' AND tc.TABLE_SCHEMA = c.TABLE_SCHEMA AND tc.TABLE_NAME = c.TABLE_NAME AND k.COLUMN_NAME = c.COLUMN_NAME) \
                   THEN 'PRI' ELSE '' END \
                   FROM INFORMATION_SCHEMA.COLUMNS c WHERE c.TABLE_SCHEMA = @P1 AND c.TABLE_NAME = @P2 ORDER BY c.ORDINAL_POSITION";
        let rows = self.strings(sql, &[Some(schema), Some(name)])?;
        Ok(rows
            .into_iter()
            .map(|r| Column { name: r[0].clone(), ty: readable_type(&r[1], &r[2], &r[3], &r[4], &r[5]), nullable: r[6] == "YES", key: r[7].clone() })
            .collect())
    }

    /// The first `n` rows of a table (TOP n), and whether there were more.
    pub fn rows(&mut self, database: &str, table: &str, n: usize) -> Result<(Result1, bool), String> {
        self.use_db(database)?;
        let all = self.query(&format!("SELECT TOP ({}) * FROM {}", n.saturating_add(1), table_ref(table)), n)?;
        Ok(all.into_iter().find(|r| !r.0.columns.is_empty()).unwrap_or_default())
    }

    /// The plan the server chose for `text` (not run): a step a line, with its depth.
    pub fn plan(&mut self, text: &str) -> Result<Vec<(usize, String)>, String> {
        self.query("SET SHOWPLAN_TEXT ON", 0)?;
        let r = self.query(text, usize::MAX);
        let off = self.query("SET SHOWPLAN_TEXT OFF", 0);
        let lines: Vec<String> = r?.into_iter().flat_map(|(r, _)| r.rows).filter_map(|row| row.into_iter().next().flatten()).collect();
        off?;
        Ok(plan_lines(&lines))
    }

    /// Starts a transaction on this connection (BEGIN TRANSACTION).
    pub fn begin(&mut self) -> Result<(), String> {
        self.query("BEGIN TRANSACTION", 0)?;
        if self.st.tran == 0 {
            return Err("the server began no transaction".into());
        }
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), String> {
        self.query("COMMIT TRANSACTION", 0).map(|_| ())
    }

    /// Undoes the transaction, unless the server already has (an error can end one).
    pub fn rollback(&mut self) -> Result<(), String> {
        self.query("IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION", 0).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT_REPLY: u8 = 0x04;

    fn bytes(hexes: &str) -> Vec<u8> {
        hexes.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
    }

    /// One reply packet (type 4, end of message) around `payload`.
    fn reply(payload: &[u8]) -> Vec<u8> {
        let mut id = 1;
        packets(PT_REPLY, payload, 32767, &mut id)
    }

    fn read(answer: &[u8], st: &mut Session, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut c = std::io::Cursor::new(answer.to_vec());
        let mut m = Msg::new(&mut c);
        let r = tokens(&mut m, st, max);
        m.drain();
        r
    }

    /// [MS-TDS] 4.1: the Pre-Login request.
    #[test]
    fn prelogin_matches_the_spec() {
        let want = bytes(
            "12 01 00 2F 00 00 01 00 00 00 1A 00 06 01 00 20 \
             00 01 02 00 21 00 01 03 00 22 00 04 04 00 26 00 \
             01 FF 09 00 00 00 00 00 01 00 B8 0D 00 00 01",
        );
        let p = prelogin(&[(0, vec![9, 0, 0, 0, 0, 0]), (1, vec![1]), (2, vec![0]), (3, 0x0DB8u32.to_le_bytes().to_vec()), (4, vec![1])]);
        let mut id = 1;
        assert_eq!(packets(PT_PRELOGIN, &p, PACKET, &mut id), want);
        let o = prelogin_options(&p).unwrap();
        assert_eq!(o.len(), 5);
        assert_eq!(o[0], (0, vec![9, 0, 0, 0, 0, 0]));
        assert_eq!(o[3], (3, vec![0xB8, 0x0D, 0, 0]));
        assert!(prelogin_options(&[0, 0, 0x50, 0, 6, 0xFF]).is_err());
    }

    /// [MS-TDS] 4.2: the LOGIN7 request (TDS 7.2, no password, no FeatureExt).
    #[test]
    fn login7_matches_the_spec() {
        let want = bytes(
            "10 01 00 90 00 00 01 00 88 00 00 00 02 00 09 72 \
             00 10 00 00 00 00 00 07 00 01 00 00 00 00 00 00 \
             E0 03 00 00 00 00 00 00 09 04 00 00 5E 00 08 00 \
             6E 00 02 00 72 00 00 00 72 00 07 00 80 00 00 00 \
             80 00 00 00 80 00 04 00 88 00 00 00 88 00 00 00 \
             00 50 8B E2 B7 8F 88 00 00 00 88 00 00 00 88 00 \
             00 00 00 00 00 00 73 00 6B 00 6F 00 73 00 74 00 \
             6F 00 76 00 31 00 73 00 61 00 4F 00 53 00 51 00 \
             4C 00 2D 00 33 00 32 00 4F 00 44 00 42 00 43 00",
        );
        let l = login7(&Login7 {
            tds_version: 0x7209_0002,
            packet_size: 4096,
            prog_version: 0x0700_0000,
            pid: 0x100,
            connection_id: 0,
            flags1: 0xE0,
            flags2: 0x03,
            type_flags: 0,
            flags3: 0,
            time_zone: 0,
            lcid: 0x0409,
            host: "skostov1",
            user: "sa",
            password: "",
            app: "OSQL-32",
            server: "",
            library: "ODBC",
            language: "",
            database: "",
            client_id: [0x00, 0x50, 0x8B, 0xE2, 0xB7, 0x8F],
            features: None,
        });
        let mut id = 1;
        assert_eq!(packets(PT_LOGIN7, &l, PACKET, &mut id), want);
    }

    /// The password scramble of 2.2.6.4: swap the halves, XOR 0xA5; the server's undoing gives
    /// every byte back.
    #[test]
    fn password_is_scrambled_as_the_spec_says() {
        assert_eq!(scramble("a"), vec![0xB3, 0xA5]);
        // ก is U+0E01: bytes 01 0E.
        assert_eq!(scramble("ก"), vec![0x10 ^ 0xA5, 0xE0 ^ 0xA5]);
        for b in 0..=255u8 {
            let s = b.rotate_left(4) ^ 0xA5;
            assert_eq!((s ^ 0xA5).rotate_left(4), b);
        }
    }

    /// TDS 7.4's LOGIN7: ibExtension points at a DWORD holding the FeatureExt block's offset;
    /// the password and database sit where their offsets say.
    #[test]
    fn login7_with_feature_ext() {
        let f = [0x0A, 1, 0, 0, 0, 1, 0xFF];
        let l = login7(&Login7 {
            tds_version: TDS74,
            packet_size: 4096,
            prog_version: 0,
            pid: 7,
            connection_id: 0,
            flags1: 0xE0,
            flags2: 0x03,
            type_flags: 0,
            flags3: 0x10,
            time_zone: 0,
            lcid: 0x0409,
            host: "pc",
            user: "sa",
            password: "รหัส",
            app: "Phai Studio",
            server: "db",
            library: "Phai",
            language: "us_english",
            database: "ร้าน",
            client_id: [0; 6],
            features: Some(&f),
        });
        let u16at = |i: usize| u16::from_le_bytes([l[i], l[i + 1]]) as usize;
        assert_eq!(u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize, l.len());
        assert_eq!(&l[4..8], &[0x04, 0, 0, 0x74]);
        // ibPassword, cchPassword
        let (pw, n) = (u16at(44), u16at(46));
        assert_eq!(n, 4);
        assert_eq!(&l[pw..pw + 8], &scramble("รหัส")[..]);
        // ibExtension, cbExtension
        let (ext, n) = (u16at(56), u16at(58));
        assert_eq!(n, 4);
        let fe = u32::from_le_bytes([l[ext], l[ext + 1], l[ext + 2], l[ext + 3]]) as usize;
        assert_eq!(&l[fe..], &f);
        // ibDatabase, cchDatabase
        let (db, n) = (u16at(68), u16at(70));
        assert_eq!(utf16(&l[db..db + n * 2]), "ร้าน");
    }

    /// [MS-TDS] 4.4: the Login Response - database, collation, language and packet size
    /// changes, two INFOs, LOGINACK and DONE.
    #[test]
    fn login_response_from_the_spec() {
        let answer = bytes(
            "04 01 01 61 00 00 01 00 E3 1B 00 01 06 6D 00 61 \
             00 73 00 74 00 65 00 72 00 06 6D 00 61 00 73 00 \
             74 00 65 00 72 00 AB 58 00 45 16 00 00 02 00 25 \
             00 43 00 68 00 61 00 6E 00 67 00 65 00 64 00 20 \
             00 64 00 61 00 74 00 61 00 62 00 61 00 73 00 65 \
             00 20 00 63 00 6F 00 6E 00 74 00 65 00 78 00 74 \
             00 20 00 74 00 6F 00 20 00 27 00 6D 00 61 00 73 \
             00 74 00 65 00 72 00 27 00 2E 00 00 00 00 00 00 \
             00 E3 08 00 07 05 09 04 D0 00 34 00 E3 17 00 02 \
             0A 75 00 73 00 5F 00 65 00 6E 00 67 00 6C 00 69 \
             00 73 00 68 00 00 E3 13 00 04 04 34 00 30 00 39 \
             00 36 00 04 34 00 30 00 39 00 36 00 AB 5C 00 47 \
             16 00 00 01 00 27 00 43 00 68 00 61 00 6E 00 67 \
             00 65 00 64 00 20 00 6C 00 61 00 6E 00 67 00 75 \
             00 61 00 67 00 65 00 20 00 73 00 65 00 74 00 74 \
             00 69 00 6E 00 67 00 20 00 74 00 6F 00 20 00 75 \
             00 73 00 5F 00 65 00 6E 00 67 00 6C 00 69 00 73 \
             00 68 00 2E 00 00 00 00 00 00 00 AD 36 00 01 72 \
             09 00 02 16 4D 00 69 00 63 00 72 00 6F 00 73 00 \
             6F 00 66 00 74 00 20 00 53 00 51 00 4C 00 20 00 \
             53 00 65 00 72 00 76 00 65 00 72 00 00 00 00 00 \
             00 00 00 00 FD 00 00 00 00 00 00 00 00 00 00 00 \
             00",
        );
        assert_eq!(answer.len(), 0x161);
        let mut st = Session { packet: 512, ..Default::default() };
        let r = read(&answer, &mut st, 0).unwrap();
        assert!(r.is_empty());
        assert_eq!(st.database, "master");
        assert_eq!(st.packet, 4096);
        assert_eq!(st.collation, [0x09, 0x04, 0xD0, 0x00, 0x34]);
        assert_eq!(code_page(&st.collation), 1252);
        assert_eq!(st.login, Some((0x7209_0002, "Microsoft SQL Server".to_string(), "0.0.0".to_string())));
        // The first INFO token's body (after its type and length at 0x26).
        assert_eq!(message(&answer[0x29..0x29 + 0x58]).unwrap(), "Msg 5701, Level 0, State 2, Line 0: Changed database context to 'master'.");
    }

    /// [MS-TDS] 4.6 and 4.7: the SQL batch request, byte for byte, and the server's answer
    /// read as one column `bar` with the row `foo`.
    #[test]
    fn sql_batch_matches_the_spec() {
        let request = bytes(
            "01 01 00 5C 00 00 01 00 16 00 00 00 12 00 00 00 \
             02 00 00 00 00 00 00 00 00 01 00 00 00 00 0A 00 \
             73 00 65 00 6C 00 65 00 63 00 74 00 20 00 27 00 \
             66 00 6F 00 6F 00 27 00 20 00 61 00 73 00 20 00 \
             27 00 62 00 61 00 72 00 27 00 0A 00 20 00 20 00 \
             20 00 20 00 20 00 20 00 20 00 20 00",
        );
        let answer = bytes(
            "04 01 00 33 00 00 01 00 81 01 00 00 00 00 00 20 \
             00 A7 03 00 09 04 D0 00 34 03 62 00 61 00 72 00 \
             D1 03 00 66 6F 6F FD 10 00 C1 00 01 00 00 00 00 \
             00 00 00",
        );
        // The example's descriptor bytes (00 .. 01) and no outstanding request.
        let text = "\nselect 'foo' as 'bar'\n        ";
        let mut id = 1;
        assert_eq!(packets(PT_BATCH, &[all_headers(1 << 56, 0), ucs2(text)].concat(), PACKET, &mut id), request);
        // Outside a transaction the connection sends descriptor 0 and one request, as the
        // Transaction Descriptor Header section asks; the rest is the example's.
        let mut c = Conn::with(Stream::Mem(std::io::Cursor::new(answer), Vec::new()));
        let r = c.query(text, 100).unwrap();
        let Stream::Mem(_, sent) = &c.s else { unreachable!() };
        assert_eq!((&sent[..18], &sent[18..30], &sent[30..]), (&request[..18], &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0][..], &request[30..]));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0.columns, vec!["bar"]);
        assert_eq!(r[0].0.rows, vec![vec![Some("foo".to_string())]]);
        assert!(!r[0].1);
    }

    /// [MS-TDS] 4.8: the RPC request, byte for byte.
    #[test]
    fn rpc_matches_the_spec() {
        let want = bytes(
            "03 01 00 2F 00 00 01 00 16 00 00 00 12 00 00 00 \
             02 00 00 00 00 00 00 00 00 01 00 00 00 00 04 00 \
             66 00 6F 00 6F 00 33 00 00 00 00 02 26 02 00",
        );
        let p = Param { name: String::new(), status: 0x02, type_info: vec![0x26, 0x02], value: vec![0x00] };
        let mut id = 1;
        assert_eq!(packets(PT_RPC, &rpc(all_headers(1 << 56, 0), Proc::Name("foo3"), 0, &[p]), PACKET, &mut id), want);
    }

    /// sp_executesql by its number (0xFFFF, 10), the statement, the definitions and each value
    /// as NVARCHAR; NULL is 0xFFFF; the transaction's descriptor in ALL_HEADERS.
    #[test]
    fn execute_sends_sp_executesql() {
        let coll = [0x1E, 0x04, 0xD0, 0x00, 0x00];
        let b = rpc(all_headers(0x1122_3344_5566_7788, 1), Proc::Id(10), 0, &executesql("UPDATE t SET a = @P1 WHERE b = @P2", &[Some("ไทย"), None], coll));
        assert_eq!(&b[10..18], &0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(&b[22..26], &[0xFF, 0xFF, 10, 0]);
        assert_eq!(&b[26..28], &[0, 0]);
        let mut r = &b[28..];
        let mut params = Vec::new();
        for _ in 0..4 {
            let name = r.b_varchar().unwrap();
            assert_eq!(r.u8().unwrap(), 0);
            let ty = type_info(&mut r).unwrap();
            assert_eq!((ty.t, ty.cp, ty.plp), (NVARCHAR, 874, false));
            params.push((name, read_value(&mut r, &ty).unwrap().map(|v| text(&ty, &v))));
        }
        assert!(r.is_empty());
        assert_eq!(params[0], (String::new(), Some("UPDATE t SET a = @P1 WHERE b = @P2".into())));
        assert_eq!(params[1], (String::new(), Some("@P1 nvarchar(4000), @P2 nvarchar(4000)".into())));
        assert_eq!(params[2], ("@P1".into(), Some("ไทย".into())));
        assert_eq!(params[3], ("@P2".into(), None));
        // A long value goes as nvarchar(max), PLP.
        let long = "ก".repeat(5000);
        let ps = executesql("SELECT @P1", &[Some(&long)], coll);
        let mut r = &ps[1].value[..];
        assert_eq!(utf16(&read_value(&mut r, &Ty { t: NVARCHAR, ..Default::default() }).unwrap().unwrap()), "@P1 nvarchar(max)");
        assert_eq!(&ps[2].type_info[1..3], &[0xFF, 0xFF]);
        let mut r = &ps[2].value[..];
        assert_eq!(utf16(&plp(&mut r).unwrap().unwrap()), long);
    }

    /// Builds a token stream: COLMETADATA for `cols` (name, TYPE_INFO bytes), each row's value
    /// bytes as a ROW token, then DONE with a count.
    fn stream(cols: &[(&str, Vec<u8>)], rows: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0x81];
        b.extend_from_slice(&(cols.len() as u16).to_le_bytes());
        for (name, ti) in cols {
            b.extend_from_slice(&[0, 0, 0, 0, 0x09, 0x00]);
            b.extend_from_slice(ti);
            b.push(name.encode_utf16().count() as u8);
            b.extend_from_slice(&ucs2(name));
        }
        for r in rows {
            b.push(0xD1);
            b.extend_from_slice(r);
        }
        b.extend_from_slice(&[0xFD, 0x10, 0x00, 0xC1, 0x00]);
        b.extend_from_slice(&(rows.len() as u64).to_le_bytes());
        b
    }

    fn one(ti: Vec<u8>, value: Vec<u8>) -> Option<String> {
        let mut st = Session::default();
        let r = read(&reply(&stream(&[("v", ti)], &[value])), &mut st, 10).unwrap();
        r[0].0.rows[0][0].clone()
    }

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn integers_bits_floats_and_money() {
        assert_eq!(one(vec![INT1], vec![255]), s("255"));
        assert_eq!(one(vec![INT2], (-2i16).to_le_bytes().to_vec()), s("-2"));
        assert_eq!(one(vec![INT4], (-2_000_000_000i32).to_le_bytes().to_vec()), s("-2000000000"));
        assert_eq!(one(vec![INT8], i64::MIN.to_le_bytes().to_vec()), s("-9223372036854775808"));
        assert_eq!(one(vec![INTN, 4], [vec![4], 77i32.to_le_bytes().to_vec()].concat()), s("77"));
        assert_eq!(one(vec![INTN, 1], vec![1, 200]), s("200"));
        assert_eq!(one(vec![INTN, 8], vec![0]), None);
        assert_eq!(one(vec![BIT], vec![1]), s("1"));
        assert_eq!(one(vec![BITN, 1], vec![1, 0]), s("0"));
        assert_eq!(one(vec![BITN, 1], vec![0]), None);
        assert_eq!(one(vec![FLT8], 0.1f64.to_le_bytes().to_vec()), s("0.1"));
        assert_eq!(one(vec![FLT4], 1.5f32.to_le_bytes().to_vec()), s("1.5"));
        assert_eq!(one(vec![FLTN, 8], [vec![8], 1e300f64.to_le_bytes().to_vec()].concat()), s("1E+300"));
        assert_eq!(one(vec![FLTN, 8], [vec![8], (-2.5e-7f64).to_le_bytes().to_vec()].concat()), s("-2.5E-7"));
        assert_eq!(one(vec![FLTN, 4], [vec![4], 0.25f32.to_le_bytes().to_vec()].concat()), s("0.25"));
        // MONEY: the high 32 bits first. 123.4567 and -1.5.
        let m = 1_234_567i64;
        let mb = [((m >> 32) as i32).to_le_bytes(), (m as u32).to_le_bytes()].concat();
        assert_eq!(one(vec![MONEY], mb.clone()), s("123.4567"));
        assert_eq!(one(vec![MONEYN, 8], [vec![8], mb].concat()), s("123.4567"));
        let m = -15_000i64;
        assert_eq!(one(vec![MONEY], [((m >> 32) as i32).to_le_bytes(), (m as u32).to_le_bytes()].concat()), s("-1.5000"));
        assert_eq!(one(vec![MONEY4], (-15_000i32).to_le_bytes().to_vec()), s("-1.5000"));
        assert_eq!(one(vec![MONEYN, 4], vec![0]), None);
    }

    #[test]
    fn decimals_and_guids() {
        // decimal(10,2) 12345.67, negative, and NULL; numeric(38,0) at its biggest.
        let v = 1_234_567u32.to_le_bytes();
        assert_eq!(one(vec![DECIMALN, 5, 10, 2], [vec![5, 1], v.to_vec()].concat()), s("12345.67"));
        assert_eq!(one(vec![DECIMALN, 5, 10, 2], [vec![5, 0], v.to_vec()].concat()), s("-12345.67"));
        assert_eq!(one(vec![NUMERICN, 9, 18, 4], [vec![9, 1], 5u64.to_le_bytes().to_vec()].concat()), s("0.0005"));
        assert_eq!(one(vec![DECIMALN, 5, 10, 2], vec![0]), None);
        let big = 10u128.pow(38) - 1;
        assert_eq!(one(vec![NUMERICN, 17, 38, 0], [vec![17, 1], big.to_le_bytes().to_vec()].concat()), s(&"9".repeat(38)));
        // 6F9619FF-8B86-D011-B42D-00C04FC964FF as it goes on the wire.
        let g = bytes("FF 19 96 6F 86 8B 11 D0 B4 2D 00 C0 4F C9 64 FF");
        assert_eq!(one(vec![GUID, 16], [vec![16], g].concat()), s("6F9619FF-8B86-D011-B42D-00C04FC964FF"));
        assert_eq!(one(vec![GUID, 16], vec![0]), None);
    }

    #[test]
    fn dates_and_times() {
        // date 2024-01-02: 738886 days after 0001-01-01.
        let d = 738_886u32.to_le_bytes()[..3].to_vec();
        assert_eq!(one(vec![DATEN], [vec![3], d.clone()].concat()), s("2024-01-02"));
        assert_eq!(one(vec![DATEN], vec![3, 0, 0, 0]), s("0001-01-01"));
        assert_eq!(one(vec![DATEN], [vec![3], 3_652_058u32.to_le_bytes()[..3].to_vec()].concat()), s("9999-12-31"));
        assert_eq!(one(vec![DATEN], vec![0]), None);
        // time(7) 12:34:56.1234567, time(0) 23:59:59, time(3).
        let t7 = (45_296u64 * 10_000_000 + 1_234_567).to_le_bytes()[..5].to_vec();
        assert_eq!(one(vec![TIMEN, 7], [vec![5], t7.clone()].concat()), s("12:34:56.1234567"));
        assert_eq!(one(vec![TIMEN, 0], [vec![3], 86_399u32.to_le_bytes()[..3].to_vec()].concat()), s("23:59:59"));
        assert_eq!(one(vec![TIMEN, 3], [vec![4], 3_723_004u32.to_le_bytes().to_vec()].concat()), s("01:02:03.004"));
        // datetime2(7); datetimeoffset(7): 2024-01-01 20:00 UTC at +07:00 is 2024-01-02 03:00.
        assert_eq!(one(vec![DATETIME2N, 7], [vec![8], t7, d].concat()), s("2024-01-02 12:34:56.1234567"));
        let t20 = (20u64 * 3600 * 10_000_000).to_le_bytes()[..5].to_vec();
        let d1 = 738_885u32.to_le_bytes()[..3].to_vec();
        assert_eq!(one(vec![DATETIMEOFFSETN, 7], [vec![10], t20.clone(), d1.clone(), 420i16.to_le_bytes().to_vec()].concat()), s("2024-01-02 03:00:00.0000000 +07:00"));
        assert_eq!(one(vec![DATETIMEOFFSETN, 7], [vec![10], t20, d1, (-330i16).to_le_bytes().to_vec()].concat()), s("2024-01-01 14:30:00.0000000 -05:30"));
        assert_eq!(one(vec![DATETIMEOFFSETN, 0], vec![0]), None);
        // datetime: 2024-01-02 is day 45291 after 1900-01-01; ticks are 1/300 s.
        let dt = |days: i32, ticks: u32| [days.to_le_bytes(), ticks.to_le_bytes()].concat();
        assert_eq!(one(vec![DATETIME], dt(0, 0)), s("1900-01-01 00:00:00.000"));
        assert_eq!(one(vec![DATETIME], dt(45_291, (3 * 3600 + 4 * 60 + 5) * 300 + 37)), s("2024-01-02 03:04:05.123"));
        assert_eq!(one(vec![DATETIME], dt(-1, 2)), s("1899-12-31 00:00:00.007"));
        assert_eq!(one(vec![DATETIME], dt(0, 25_919_999)), s("1900-01-01 23:59:59.997"));
        assert_eq!(one(vec![DATETIMN, 8], [vec![8], dt(45_291, 0)].concat()), s("2024-01-02 00:00:00.000"));
        // smalldatetime: days and minutes.
        let sd = [45_291u16.to_le_bytes(), (3u16 * 60 + 4).to_le_bytes()].concat();
        assert_eq!(one(vec![DATETIM4], sd.clone()), s("2024-01-02 03:04:00"));
        assert_eq!(one(vec![DATETIMN, 4], [vec![4], sd].concat()), s("2024-01-02 03:04:00"));
        assert_eq!(one(vec![DATETIMN, 8], vec![0]), None);
    }

    /// Thai in varchar under a Thai collation (code page 874), Western and UTF-8 ones, another
    /// code page's ASCII; Thai in nvarchar; binary as 0x hex.
    #[test]
    fn text_in_its_code_page() {
        let thai_ci_as = [0x1E, 0x04, 0xD0, 0x00, 0x00];
        let ti = |t: u8, c: [u8; 5]| [vec![t, 100, 0], c.to_vec()].concat();
        let v = |b: &[u8]| [(b.len() as u16).to_le_bytes().to_vec(), b.to_vec()].concat();
        assert_eq!(one(ti(BIGVARCHR, thai_ci_as), v(&bytes("ca c7 d1 ca b4 d5"))), s("สวัสดี"));
        assert_eq!(one(ti(BIGCHAR, thai_ci_as), v(&bytes("df fb 80 41"))), s("฿๛€A"));
        let latin1_cp1 = [0x09, 0x04, 0xD0, 0x00, 0x34];
        assert_eq!(one(ti(BIGVARCHR, latin1_cp1), v(&bytes("63 61 66 e9 20 80"))), s("café €"));
        let utf8 = [0x09, 0x04, 0xD0, 0x04, 0x00];
        assert_eq!(one(ti(BIGVARCHR, utf8), v("ไทย".as_bytes())), s("ไทย"));
        let cyrillic = [0x19, 0x04, 0xD0, 0x00, 0x00];
        assert_eq!(code_page(&cyrillic), 1251);
        assert_eq!(one(ti(BIGVARCHR, cyrillic), v(&[b'O', b'K', 0xCF])), s("OK\u{FFFD}"));
        assert_eq!(one(ti(NVARCHAR, latin1_cp1), v(&ucs2("ภาษาไทย"))), s("ภาษาไทย"));
        assert_eq!(one(ti(NCHAR, latin1_cp1), v(&ucs2("ก  "))), s("ก  "));
        assert_eq!(one(ti(NVARCHAR, latin1_cp1), vec![0xFF, 0xFF]), None);
        assert_eq!(one(ti(NVARCHAR, latin1_cp1), vec![0, 0]), s(""));
        assert_eq!(one(vec![BIGVARBIN, 10, 0], v(&[0xDE, 0xAD, 0x01])), s("0xDEAD01"));
        assert_eq!(one(vec![BIGBINARY, 2, 0], v(&[0, 0xFF])), s("0x00FF"));
        assert_eq!(code_page(&[0x11, 0x04, 0xD0, 0, 0]), 932);
        assert_eq!(code_page(&[0x04, 0x08, 0xD0, 0, 0]), 936);
        assert_eq!(code_page(&[0x04, 0x04, 0xD0, 0, 0]), 950);
    }

    /// nvarchar(max) in PLP chunks, the value cut across packets in the middle of chunks and of
    /// characters; NULL, empty and unknown-length PLP values; XML.
    #[test]
    fn plp_across_packets() {
        let max = |t: u8| [vec![t, 0xFF, 0xFF], vec![0x1E, 0x04, 0xD0, 0x00, 0x00]].concat();
        let text = "ข้อความยาว ".repeat(40);
        let b = ucs2(&text);
        let mut v = (b.len() as u64).to_le_bytes().to_vec();
        for c in b.chunks(301) {
            v.extend_from_slice(&(c.len() as u32).to_le_bytes());
            v.extend_from_slice(c);
        }
        v.extend_from_slice(&0u32.to_le_bytes());
        let null = u64::MAX.to_le_bytes().to_vec();
        let empty = [0u64.to_le_bytes().to_vec(), 0u32.to_le_bytes().to_vec()].concat();
        let unknown = [(u64::MAX - 1).to_le_bytes().to_vec(), 3u32.to_le_bytes().to_vec(), b"abc".to_vec(), 0u32.to_le_bytes().to_vec()].concat();
        let xml = [(6u64).to_le_bytes().to_vec(), 6u32.to_le_bytes().to_vec(), ucs2("<a/>")[..6].to_vec(), 0u32.to_le_bytes().to_vec()].concat();
        let body = stream(&[("a", max(NVARCHAR)), ("b", max(BIGVARCHR)), ("x", vec![XML, 0])], &[[v, null.clone(), null].concat(), [empty, unknown, xml].concat()]);
        // Packets of 512 bytes: the long value crosses several.
        let mut id = 1;
        let answer = packets(PT_REPLY, &body, 512, &mut id);
        assert!(answer.len() > 1024);
        let mut st = Session::default();
        let r = read(&answer, &mut st, 10).unwrap();
        assert_eq!(r[0].0.columns, vec!["a", "b", "x"]);
        assert_eq!(r[0].0.rows[0], vec![Some(text), None, None]);
        assert_eq!(r[0].0.rows[1], vec![s(""), s("abc"), s("<a/")]);
    }

    /// TEXT, NTEXT and IMAGE: their table name in COLMETADATA; a text pointer and timestamp
    /// before each value, none for NULL.
    #[test]
    fn text_ntext_image() {
        let coll = vec![0x1E, 0x04, 0xD0, 0x00, 0x00];
        let table = [vec![1u8], 1u16.to_le_bytes().to_vec(), ucs2("t")].concat();
        let ti = |t: u8, c: &[u8]| [vec![t], 0x7FFF_FFFFu32.to_le_bytes().to_vec(), c.to_vec(), table.clone()].concat();
        let val = |b: &[u8]| [vec![16], vec![0xAB; 16], vec![0; 8], (b.len() as u32).to_le_bytes().to_vec(), b.to_vec()].concat();
        let body = stream(&[("t", ti(TEXT, &coll)), ("n", ti(NTEXT, &coll)), ("i", ti(IMAGE, &[]))], &[[val(&bytes("ca c7 d1 ca b4 d5")), val(&ucs2("ไทย")), val(&[1, 2])].concat(), vec![0, 0, 0]]);
        let mut st = Session::default();
        let r = read(&reply(&body), &mut st, 10).unwrap();
        assert_eq!(r[0].0.rows[0], vec![s("สวัสดี"), s("ไทย"), s("0x0102")]);
        assert_eq!(r[0].0.rows[1], vec![None, None, None]);
    }

    /// sql_variant: an int, an nvarchar, a varchar in cp874, a decimal(5,2), a datetime2(0);
    /// NULL is length 0.
    #[test]
    fn sql_variant_shows_its_base_value() {
        let ti = vec![SSVARIANT, 0x1F, 0x1F, 0, 0];
        let v = |d: Vec<u8>| [(d.len() as u32).to_le_bytes().to_vec(), d].concat();
        assert_eq!(one(ti.clone(), v([vec![INT4, 0], 42i32.to_le_bytes().to_vec()].concat())), s("42"));
        assert_eq!(one(ti.clone(), v([vec![NVARCHAR, 7], vec![0x1E, 0x04, 0xD0, 0, 0, 100, 0], ucs2("ไทย")].concat())), s("ไทย"));
        assert_eq!(one(ti.clone(), v([vec![BIGVARCHR, 7], vec![0x1E, 0x04, 0xD0, 0, 0, 100, 0], bytes("ca c7")].concat())), s("สว"));
        assert_eq!(one(ti.clone(), v([vec![DECIMALN, 2, 5, 2, 1], 12_345u32.to_le_bytes().to_vec()].concat())), s("123.45"));
        assert_eq!(one(ti.clone(), v([vec![DATETIME2N, 1, 0], 3_600u32.to_le_bytes()[..3].to_vec(), 738_886u32.to_le_bytes()[..3].to_vec()].concat())), s("2024-01-02 01:00:00"));
        assert_eq!(one(ti, vec![0, 0, 0, 0]), None);
    }

    /// NBCROW: the null bitmap, then only the values that are there; rows past `max` cut; a
    /// statement's count as a result, a procedure's DONEPROC and a count-less DONE not.
    #[test]
    fn nbcrow_and_cut_and_counts() {
        let cols: Vec<(&str, Vec<u8>)> = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"].iter().map(|n| (*n, vec![INTN, 4])).collect();
        let mut body = stream(&cols, &[]);
        body.truncate(body.len() - 13);
        // Columns 1, 3 and 9 NULL.
        let mut row = vec![0xD2, 0b0000_1010, 0b0000_0010];
        for i in [0i32, 2, 4, 5, 6, 7, 8] {
            row.push(4);
            row.extend_from_slice(&i.to_le_bytes());
        }
        for _ in 0..3 {
            body.extend_from_slice(&row);
        }
        body.extend_from_slice(&[0xFD, 0x11, 0x00, 0xC1, 0x00]);
        body.extend_from_slice(&3u64.to_le_bytes());
        body.extend_from_slice(&[0xFF, 0x11, 0x00, 0xC5, 0x00]);
        body.extend_from_slice(&7u64.to_le_bytes());
        body.extend_from_slice(&[0x79, 0, 0, 0, 0]);
        body.extend_from_slice(&[0xFE, 0x10, 0x00, 0xE0, 0x00]);
        body.extend_from_slice(&7u64.to_le_bytes());
        body.extend_from_slice(&[0xFD, 0x00, 0x00, 0xE0, 0x00]);
        body.extend_from_slice(&0u64.to_le_bytes());
        let mut st = Session::default();
        let r = read(&reply(&body), &mut st, 2).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].0.rows.len(), 2);
        assert!(r[0].1);
        assert_eq!(r[0].0.rows[0], vec![s("0"), None, s("2"), None, s("4"), s("5"), s("6"), s("7"), s("8"), None]);
        assert_eq!((r[1].0.affected, r[1].0.columns.is_empty()), (7, true));
    }

    /// ERROR: the message, number, level, state and line; the rest of the answer is still read.
    #[test]
    fn error_token_is_the_error() {
        let msg = "Invalid object name 'nope'.";
        let mut e = Vec::new();
        e.extend_from_slice(&208u32.to_le_bytes());
        e.extend_from_slice(&[1, 16]);
        e.extend_from_slice(&(msg.len() as u16).to_le_bytes());
        e.extend_from_slice(&ucs2(msg));
        e.push(3);
        e.extend_from_slice(&ucs2("SRV"));
        e.push(0);
        e.extend_from_slice(&2u32.to_le_bytes());
        let mut body = vec![0xAA];
        body.extend_from_slice(&(e.len() as u16).to_le_bytes());
        body.extend_from_slice(&e);
        body.extend_from_slice(&[0xFD, 0x02, 0x00, 0xC1, 0x00]);
        body.extend_from_slice(&0u64.to_le_bytes());
        let mut answer = reply(&body);
        answer.extend_from_slice(&reply(&[0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        let mut c = Conn::with(Stream::Mem(std::io::Cursor::new(answer), Vec::new()));
        assert_eq!(c.query("SELECT * FROM nope", 10).unwrap_err(), "Msg 208, Level 16, State 1, Line 2: Invalid object name 'nope'.");
        // The connection is still in step: the next answer is read whole.
        assert!(c.query("SELECT 1", 10).unwrap().is_empty());
    }

    /// BEGIN TRANSACTION's ENVCHANGE gives the descriptor the next batches carry; COMMIT's
    /// takes it away.
    #[test]
    fn transaction_descriptor_is_followed() {
        let env = |kind: u8, new: &[u8], old: &[u8]| {
            let mut b = vec![kind, new.len() as u8];
            b.extend_from_slice(new);
            b.push(old.len() as u8);
            b.extend_from_slice(old);
            [vec![0xE3], (b.len() as u16).to_le_bytes().to_vec(), b].concat()
        };
        let done = [0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let d = 0x0000_0001_0000_00A7u64.to_le_bytes();
        let mut answer = reply(&[env(8, &d, &[]), done.to_vec()].concat());
        answer.extend_from_slice(&reply(&done));
        answer.extend_from_slice(&reply(&[env(9, &[], &d), done.to_vec()].concat()));
        answer.extend_from_slice(&reply(&done));
        let mut c = Conn::with(Stream::Mem(std::io::Cursor::new(answer), Vec::new()));
        c.begin().unwrap();
        assert_eq!(c.st.tran, 0x0000_0001_0000_00A7);
        c.query("INSERT INTO t VALUES (1)", 0).unwrap();
        c.commit().unwrap();
        assert_eq!(c.st.tran, 0);
        c.query("SELECT 1", 0).unwrap();
        let Stream::Mem(_, sent) = &c.s else { unreachable!() };
        // Four batches; the descriptor sits at bytes 18..26 of each packet (in ALL_HEADERS).
        let mut at = 0;
        let mut seen = Vec::new();
        while at < sent.len() {
            let n = u16::from_be_bytes([sent[at + 2], sent[at + 3]]) as usize;
            seen.push(u64::from_le_bytes(sent[at + 18..at + 26].try_into().unwrap()));
            at += n;
        }
        assert_eq!(seen, vec![0, 0x0000_0001_0000_00A7, 0x0000_0001_0000_00A7, 0]);
    }

    /// A request longer than the packet size goes in several packets, only the last marked the
    /// end, their ids counting up; the message reader joins them again.
    #[test]
    fn long_requests_are_split() {
        let payload: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
        let mut id = 1;
        let b = packets(PT_BATCH, &payload, 4096, &mut id);
        assert_eq!(b.len(), 10_000 + 3 * 8);
        assert_eq!(&b[..8], &[1, 0, 0x10, 0x00, 0, 0, 1, 0]);
        assert_eq!(&b[4096..4104], &[1, 0, 0x10, 0x00, 0, 0, 2, 0]);
        assert_eq!(&b[8192..8200], &[1, 1, 0x07, 0x28, 0, 0, 3, 0]);
        let mut c = std::io::Cursor::new(b);
        let mut back = Vec::new();
        Msg::new(&mut c).read_to_end(&mut back).unwrap();
        assert_eq!(back, payload);
    }

    /// LOGINACK's version (16.0.4135); FEATUREEXTACK, ORDER and RETURNVALUE read through.
    #[test]
    fn loginack_featureextack_returnvalue() {
        let mut b = vec![0xAD];
        let name = ucs2("Microsoft SQL Server\0\0");
        let body = [vec![1], vec![0x74, 0, 0, 4], vec![22], name, vec![16, 0, 0x10, 0x27]].concat();
        b.extend_from_slice(&(body.len() as u16).to_le_bytes());
        b.extend_from_slice(&body);
        b.extend_from_slice(&[0xAE, 0x0A, 1, 0, 0, 0, 1, 0xFF]);
        b.extend_from_slice(&[0xA9, 2, 0, 1, 0]);
        b.extend_from_slice(&[0xAC, 1, 0, 2]);
        b.extend_from_slice(&ucs2("@o"));
        b.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, INTN, 4, 4]);
        b.extend_from_slice(&5i32.to_le_bytes());
        b.extend_from_slice(&[0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut st = Session::default();
        assert!(read(&reply(&b), &mut st, 0).unwrap().is_empty());
        assert_eq!(st.login, Some((TDS74, "Microsoft SQL Server".to_string(), "16.0.4135".to_string())));
        // A token it does not know is an error, not a hang.
        assert!(read(&reply(&[0x01, 0x02]), &mut st, 0).is_err());
    }

    #[test]
    fn types_plans_and_names() {
        assert_eq!(readable_type("nvarchar", "100", "", "", ""), "nvarchar(100)");
        assert_eq!(readable_type("nvarchar", "-1", "", "", ""), "nvarchar(max)");
        assert_eq!(readable_type("varbinary", "-1", "", "", ""), "varbinary(max)");
        assert_eq!(readable_type("decimal", "", "10", "2", ""), "decimal(10,2)");
        assert_eq!(readable_type("datetime2", "", "", "", "7"), "datetime2(7)");
        assert_eq!(readable_type("int", "", "10", "0", ""), "int");
        assert_eq!(readable_type("text", "2147483647", "", "", ""), "text");
        let lines: Vec<String> = [
            "SELECT COUNT(*) FROM t WHERE a > 1",
            "  |--Compute Scalar(DEFINE:([Expr1002]=CONVERT_IMPLICIT(int,[Expr1003],0)))",
            "       |--Stream Aggregate(DEFINE:([Expr1003]=Count(*)))",
            "            |--Clustered Index Scan(OBJECT:([db].[dbo].[t].[PK_t]), WHERE:([db].[dbo].[t].[a]>(1)))",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let p = plan_lines(&lines);
        assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
        assert!(p[3].1.starts_with("Clustered Index Scan(OBJECT:"));
        assert_eq!(bracket("a]b"), "[a]]b]");
        assert_eq!(table_ref("sales.ใบเสร็จ"), "[sales].[ใบเสร็จ]");
        assert_eq!(table_ref("t"), "[t]");
    }

    /// A whole message from the client: its packet type and its payload (type 0: it hung up).
    fn recv<S: Read>(s: &mut S) -> (u8, Vec<u8>) {
        let mut ty = 0;
        let mut out = Vec::new();
        loop {
            let mut h = [0u8; 8];
            if s.read_exact(&mut h).is_err() {
                return (0, out);
            }
            ty = if ty == 0 { h[0] } else { ty };
            let mut b = vec![0u8; u16::from_be_bytes([h[2], h[3]]) as usize - 8];
            s.read_exact(&mut b).unwrap();
            out.extend_from_slice(&b);
            if h[1] & 1 != 0 {
                return (ty, out);
            }
        }
    }

    /// A self-signed certificate for `localhost` / 127.0.0.1 and its key (PKCS#12, password
    /// `phai`), made with openssl for these tests only: the mock server's TLS.
    #[cfg(not(target_env = "musl"))] // the server side is native-tls's (src/tls.rs)
    const TEST_PFX: &str = "MIIJYQIBAzCCCScGCSqGSIb3DQEHAaCCCRgEggkUMIIJEDCCA88GCSqGSIb3DQEHBqCCA8AwggO8AgEAMIIDtQYJKoZIhvcNAQcBMBwGCiqGSIb3DQEMAQMwDgQIi2gKgveRP3YCAggAgIIDiGZoxA7YEZISFAbfUK1GtcXRYBf3QECR6/VcgYC9CGGQ8Ix6GqRf24kmkApc3ItyYKnGTZ1o29u+D5a8PLF5l9G4f1XVWdk6NljujlBHRcmCK3nCko8kl0+hhcXkNN5DUPUNLptQOjq7Z28+/L2LyDpGAAUNYIoY1g67pd6dx4rNOBUHpNO3X40JqhHhyEIIqFVqvle0WXFynev0U/y6MQlE1jVEVlQswfyWe6t7CCT5dkm87pBSCEhqEf69Yc8D/nst4IFJw1meWCrFcPlae8TD4P7bI/pMwNnbVk+8Pbf1r0+5AKtOkY4R2LDGxn3YX01ARiosJFgRRMB9ee8J9H1LeRfouHkHYmhzFqh/sTiit0BDh/Xu8BFYRi2U5k+Un7ql8fWZDulRY+6vR29c276Sr9K6+KB5UxpQ4OlIIQLFd8tFAKzDFc+EsFtuCCQHLPxSjTM7vpuf6rIQq1bpTHARuHoyxzZEf1vjI4M9BGHSqGC/fKz/haGjex1cjfNcO6npSYbEIYRHjqumCP6g3fhBAGtRmZzGTzZt9aU6ZdQ5Ci16hv8NMLVcM39NFI9LKTwhz7birE8rLtkVeo02b6xBMgQB4zentD1eZ8QH0B+ngv9AQY8Krmdb2up/M/liQfxgia3T387aqoL6enMN5aSaYlK82ZrKvrXTxuZSLoBsj3IXWG1CeI45m4a13jzx8y9L7FAES8ApoAWWuoUXr3UyGXhcF/eIfjmraSI+22ykppaw1iS+u7K/0GkkOnUBcXYu1HSZWij7x4Kr53DwqNJ16AMP6q3Zg0Xwc+6TOXlD3nG19J1cDn23xNPubnMHg82vY5JGNmnYETtzhVEuPdzzFIaK83vpVOkYARvgTnU1AoRUZog4BPHD4XC4szWk1ClPKRjjxxSlZleUZTMd7YIGxNl/UsNstJK37Y1xNoPlb++SLTgF4sHsYDWoI5DHHPSh6mPuChIZ32pCqL9NpH5W3g8zuNIaPiufIjhPGnSl9IjUm2bdXUXCPa+RHrfP5tEMp43f8crHOYjD6gV1Fk/AQ7My9epYeDLcyuC+CRsWVAOxLWDpaj4cJlhOw72fWeG0gsVkMNOur1IoqixjvTcE4DjyLKlEp8FDJYIzdHHA+ky9PGis5zRPKKGMquyksCgjCyo18aJdah+hqXbbK8eZ61kyaJzx14x/Asn7VBK0PBjNHbiln/QwggU5BgkqhkiG9w0BBwGgggUqBIIFJjCCBSIwggUeBgsqhkiG9w0BDAoBAqCCBOYwggTiMBwGCiqGSIb3DQEMAQMwDgQIrsdu+2VupvoCAggABIIEwD09gJa7QrxrozI63ZzRPk6q9RiOyySx7/PA4ziHDLOTK9c92w3c1ORFyQlLVVovBlrdlF4XdxrVYOdUDEswWdqGQdEcF/JqkPOBEajDhFalM8wbycY9CfgNOWchoaBMZxSXcVaJmpvf7Mk4lOlkA7Tv8erM72HyC+LzfcY2OeqqmLszlF3BlPQt0kjH2XaiXHDA5yOvZ5QdPrOGPoUm+GOkZLtEPRwDDxeqRwiSNaRNxbeisMi1IhM7tQXxj7jYyp/URniX1EVl7Wwu5ffNcFosuQoUCCJ66b7050FKYBP6r7EifT4f5ooQRGnrAqfXtQo+gVI00wezVQxNCKJ92npMyPURsZ++Q9GdtVN83eTUUtPYDQmWDK6TtCa8xRJRVhWmPGcpE9HTm1qT3Q/baX/H0rJLKlfhEalxYI8xOlYMOZdTFV8CU7eYWTXgoC9k3CTYuHMIxtrBaQzWsIS2CecAtnwBiXTwfU19trEq95UncDQEMco5qsJXsBJ7el3oHqeZN567rG/p72DwFO4Euc4MTOsup47L2AGgikbQbTYdN1kb+oIvWrsJ3JMy8CBEzWXhKvUtgUIxJFK5BIWL+XhL7pL6JytuOIJfkPgSkhmQ93X4UI2sVL6u4A0TgOwR6MkC00FDjfGKoFC7TvBcMmWlqEmecYIJJ5tI3QMx0rjzLMRW6AJ+EMzvKtj7Pum6UBF23Tl4J547TtYv+6SYf5geMyW4wt93U0olBGAbmEUHcgKCDGEpvi24VdDeCeIK8DWT8QiFAppeieW5b66tRBbQ/yOBqmh0kX8XgFiBu1TmXe4LmCiU0EBMCtWP+tyFec+vj38br0yEMvahaxJy+JiIQspBxxG8OH/U0nJejWLhjvzd8yMIqsTkzq1bcoglO0XTK4IbCW7UFejsFIP4RffAZ0loYZk+68ckkC4Lo5Vwwyd2BauaQ+Fk8Oj5g9dv4ipIea+/U4AatRg9IMWuv2A2WzgvrPdKGrnoF/tg9r5YRfhtQ80sDHMsIby5ewq4DjDNejwUV9nQuKgnTwZ8dC671tokreYjmM0bAphnS4vd2txBuQxAiLREn0t8LrLMlkOmy3+HLZvliAptO3/r7coFlTnl6ZoO+QkZNecvLc+i3BGvWwljJ4W/Bsa+myMIfYqGhu12iyctbSghurmW/TqNbHZG+5Tgef5LwsizLx6P/nFBt7t3DPWeE3pjnrdGtYtmz1Qv/bzNafi6Ddtd8r/i6ROijVa7uiPrz6dhWTxMGn0Jp5ukd5SSJ1SFAuMT7ShNFEc+fenqWmn4hgYG7zmN+LN9X4Ix7J60SB+4BtHAGViVQlT9Gl09bkuZNA8EYR9jc4Tk+pwMCaBUrbS+HBLrTJwN0res3H4BCDXkOfoc5rLj8WMQZErtj33JJkXlGSloJwRWYMNjQzc0FVZZEbsnEcKE16JjxtKEErZKfUFAj8+81w2jS2mYE33/IRMiSvtrXWg5aYQVqwAZ5Yx8yIPwcnGUySqBQCI0y2aFmatb0F4BftuXkz0GqGBugBR1g2T81Ufnaph01qDm7K6tXC9FTcPMCYGPpHPmvGZ5sP4bfTHBl6NayTCf0NecR34cXenViPVIK0UeCk89aDnX80gxJTAjBgkqhkiG9w0BCRUxFgQU+358DcB2O9atESH+HpPqclWlwKIwMTAhMAkGBSsOAwIaBQAEFPGssJZWm3Ap0hi9/kdmx+PluslZBAjHFN6vItX4WgICCAA=";

    /// A server of its own on 127.0.0.1: it answers PRELOGIN with `server_enc` (checking the
    /// client asked `client_enc`), does TLS inside PRELOGIN packets when encryption is on,
    /// checks the LOGIN7 it is sent (user, password unscrambled, app, database) - after it in
    /// the clear for login-only encryption - says the login is good or not, then answers the
    /// session's SET batch and one query.
    #[cfg(not(target_env = "musl"))] // the server side is native-tls's (src/tls.rs)
    fn mock(client_enc: u8, server_enc: u8, password_ok: bool) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        use base64::Engine as _;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut tcp, _) = l.accept().unwrap();
            let mut seen = Vec::new();
            let (ty, pre) = recv(&mut tcp);
            assert_eq!(ty, PT_PRELOGIN);
            let o = prelogin_options(&pre).unwrap();
            assert_eq!(o[0].0, 0);
            assert_eq!(o[1], (1, vec![client_enc]));
            let answer = prelogin(&[(0, vec![16, 0, 0x10, 0x27, 0, 0]), (1, vec![server_enc]), (2, vec![0]), (3, vec![]), (4, vec![0])]);
            tcp.write_all(&reply(&answer)).unwrap();
            let mut s = Stream::Plain(tcp.into());
            if server_enc != ENCRYPT_NOT_SUP {
                let Stream::Plain(tcp) = s else { unreachable!() };
                let pfx = base64::engine::general_purpose::STANDARD.decode(TEST_PFX).unwrap();
                let acceptor = native_tls::TlsAcceptor::new(native_tls::Identity::from_pkcs12(&pfx, "phai").unwrap()).unwrap();
                let Ok(mut t) = acceptor.accept(Tunnel { tcp: Some(tcp), handshake: true, inbuf: Vec::new(), at: 0 }) else { return seen };
                t.get_mut().handshake = false;
                s = Stream::Tls(Box::new(t));
                seen.push("TLS".to_string());
            }
            let (ty, l7) = recv(&mut s);
            if ty == 0 {
                return seen;
            }
            if server_enc == ENCRYPT_OFF {
                if let Stream::Tls(t) = &mut s {
                    let tcp = t.get_mut().tcp.take().unwrap();
                    s = Stream::Plain(tcp);
                }
            }
            assert_eq!(ty, PT_LOGIN7);
            let field = |at: usize| {
                let (i, n) = (u16::from_le_bytes([l7[at], l7[at + 1]]) as usize, u16::from_le_bytes([l7[at + 2], l7[at + 3]]) as usize);
                l7[i..i + n * 2].to_vec()
            };
            assert_eq!(&l7[4..8], &TDS74.to_le_bytes());
            seen.push(utf16(&field(40)));
            seen.push(utf16(&field(44).iter().map(|b| (b ^ 0xA5).rotate_left(4)).collect::<Vec<_>>()));
            seen.push(utf16(&field(48)));
            seen.push(utf16(&field(68)));
            let done = [0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            if !password_ok {
                let msg = "Login failed for user 'sa'.";
                let e = [18456u32.to_le_bytes().to_vec(), vec![1, 14], (msg.len() as u16).to_le_bytes().to_vec(), ucs2(msg), vec![0, 0], 1u32.to_le_bytes().to_vec()].concat();
                let body = [vec![0xAA], (e.len() as u16).to_le_bytes().to_vec(), e, vec![0xFD, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]].concat();
                s.write_all(&reply(&body)).unwrap();
                return seen;
            }
            let db = [vec![1, 4], ucs2("shop"), vec![6], ucs2("master")].concat();
            let size = [vec![4, 4], ucs2("8192"), vec![4], ucs2("4096")].concat();
            let ack = [vec![1], vec![0x74, 0, 0, 4], vec![20], ucs2("Microsoft SQL Server"), vec![16, 0, 0x10, 0x27]].concat();
            let body = [
                vec![0xE3],
                (db.len() as u16).to_le_bytes().to_vec(),
                db,
                vec![0xE3],
                (size.len() as u16).to_le_bytes().to_vec(),
                size,
                vec![0xAD],
                (ack.len() as u16).to_le_bytes().to_vec(),
                ack,
                done.to_vec(),
            ]
            .concat();
            s.write_all(&reply(&body)).unwrap();
            // The session's SET batch, then a query.
            let rows = stream(&[("ชื่อ", vec![NVARCHAR, 100, 0, 0x1E, 0x04, 0xD0, 0, 0])], &[[(6u16).to_le_bytes().to_vec(), ucs2("ไทย")].concat()]);
            for answer in [done.to_vec(), rows] {
                let (ty, b) = recv(&mut s);
                assert_eq!(ty, PT_BATCH);
                seen.push(utf16(&b[22..]));
                s.write_all(&reply(&answer)).unwrap();
            }
            seen
        });
        (port, t)
    }

    /// Connect, log in and query over a real socket, against the mock server above, in each of
    /// the spec's encryption cases: none (the server has none), the login packet only (both
    /// OFF), the whole connection (the server requires it; the client asks it). A refused login
    /// is the server's error; encryption asked of a server without it is refused; an untrusted
    /// certificate is refused when it is to be checked.
    #[cfg(not(target_env = "musl"))] // the server side is native-tls's (src/tls.rs)
    #[test]
    fn connects_to_a_server_over_tcp() {
        let login = Login { host: "127.0.0.1", port: 0, user: "sa", password: "รหัสผ่าน", database: "shop", ssl: false, trust_cert: false, ssh: None };
        for (client, server, ssl, tls) in [
            (ENCRYPT_OFF, ENCRYPT_NOT_SUP, false, false),
            (ENCRYPT_OFF, ENCRYPT_OFF, false, true),
            (ENCRYPT_OFF, ENCRYPT_REQ, false, true),
            (ENCRYPT_ON, ENCRYPT_ON, true, true),
        ] {
            let (port, h) = mock(client, server, true);
            let mut c = Conn::connect(&Login { port, ssl, trust_cert: ssl, ..login }).unwrap();
            assert_eq!(c.server_version, "16.0.4135");
            assert_eq!((c.st.database.as_str(), c.st.packet), ("shop", 8192));
            assert_eq!(matches!(c.s, Stream::Tls(_)), tls && server != ENCRYPT_OFF);
            let r = c.query("SELECT N'ไทย' AS ชื่อ", 10).unwrap();
            assert_eq!((r[0].0.columns.clone(), r[0].0.rows.clone()), (vec!["ชื่อ".to_string()], vec![vec![s("ไทย")]]));
            let mut seen = h.join().unwrap();
            assert_eq!(seen.first().map(String::as_str) == Some("TLS"), tls, "{server}");
            if tls {
                seen.remove(0);
            }
            assert_eq!(&seen[..4], &["sa", "รหัสผ่าน", "Phai Studio", "shop"]);
            assert!(seen[4].starts_with("SET QUOTED_IDENTIFIER ON;"));
            assert_eq!(seen[5], "SELECT N'ไทย' AS ชื่อ");
        }

        // The certificate checked: this one is self-signed, so the connection is refused.
        let (port, server) = mock(ENCRYPT_ON, ENCRYPT_ON, true);
        let e = Conn::connect(&Login { port, ssl: true, trust_cert: false, ..login }).err().unwrap();
        assert!(e.starts_with("TLS: "), "{e}");
        server.join().unwrap();

        let (port, server) = mock(ENCRYPT_OFF, ENCRYPT_NOT_SUP, false);
        let e = Conn::connect(&Login { port, ..login }).err().unwrap();
        assert_eq!(e, "Msg 18456, Level 14, State 1, Line 1: Login failed for user 'sa'.");
        server.join().unwrap();

        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            recv(&mut s);
            s.write_all(&reply(&prelogin(&[(0, vec![16, 0, 0, 0, 0, 0]), (1, vec![ENCRYPT_NOT_SUP])]))).unwrap();
        });
        let e = Conn::connect(&Login { port, ssl: true, ..login }).err().unwrap();
        assert!(e.contains("does not offer encryption"), "{e}");
        server.join().unwrap();
    }

    /// The live server, when `PHAI_TEST_SQLSERVER` is `host:port:user:password:database`.
    fn live() -> Option<(String, u16, String, String, String)> {
        let v = std::env::var("PHAI_TEST_SQLSERVER").ok()?;
        let mut it = v.splitn(4, ':');
        let (host, port, user, rest) = (it.next()?, it.next()?.parse().ok()?, it.next()?, it.next()?);
        let (password, database) = rest.rsplit_once(':')?;
        Some((host.into(), port, user.into(), password.into(), database.into()))
    }

    #[test]
    fn live_server() {
        let Some((host, port, user, password, database)) = live() else {
            eprintln!("PHAI_TEST_SQLSERVER not set: the live SQL Server test is skipped");
            return;
        };
        let login = |password: &str, ssl: bool| Conn::connect(&Login { host: &host, port, user: &user, password, database: &database, ssl, trust_cert: true, ssh: None });
        let mut c = login(&password, false).unwrap();
        assert_eq!(c.server_version.split('.').count(), 3, "{}", c.server_version);
        // Thai both ways, in nvarchar and in a Thai varchar; a NULL value.
        c.query("CREATE TABLE #t (id int PRIMARY KEY, n nvarchar(50) NULL, v varchar(50) COLLATE Thai_CI_AS NULL)", 0).unwrap();
        assert_eq!(c.execute("INSERT INTO #t VALUES (1, @P1, @P1)", &[Some("สวัสดีครับ")], 10).unwrap().0.affected, 1);
        assert_eq!(c.execute("INSERT INTO #t VALUES (@P1, @P2, NULL)", &[Some("2"), None], 10).unwrap().0.affected, 1);
        let r = c.query("SELECT n, v FROM #t ORDER BY id", 10).unwrap();
        assert_eq!(r[0].0.rows, vec![vec![s("สวัสดีครับ"), s("สวัสดีครับ")], vec![None, None]]);
        let (r, _) = c.execute("SELECT v FROM #t WHERE n = @P1", &[Some("สวัสดีครับ")], 10).unwrap();
        assert_eq!(r.rows, vec![vec![s("สวัสดีครับ")]]);
        // Types.
        let r = c
            .query(
                "SELECT CAST(255 AS tinyint), CAST(-5 AS smallint), 7, CAST(1 AS bigint), CAST(1 AS bit), CAST(0.5 AS float), CAST(0.25 AS real), \
                 CAST(1.5 AS money), CAST(-1.5 AS smallmoney), CAST(12345.67 AS decimal(10,2)), CAST('6F9619FF-8B86-D011-B42D-00C04FC964FF' AS uniqueidentifier), \
                 CAST('2024-01-02' AS date), CAST('12:34:56.1234567' AS time(7)), CAST('2024-01-02 03:04:05.1234567' AS datetime2(7)), \
                 CAST('2024-01-02 03:04:05.1234567 +07:00' AS datetimeoffset(7)), CAST('2024-01-02T03:04:05.123' AS datetime), CAST('2024-01-02T03:04:00' AS smalldatetime), \
                 CAST(N'ไทย' AS nvarchar(max)), CAST(0xDEAD AS varbinary(max)), CAST(N'<a>ก</a>' AS xml), CAST(N'ข' AS sql_variant), NULL",
                10,
            )
            .unwrap();
        let want = [
            "255", "-5", "7", "1", "1", "0.5", "0.25", "1.5000", "-1.5000", "12345.67", "6F9619FF-8B86-D011-B42D-00C04FC964FF", "2024-01-02", "12:34:56.1234567",
            "2024-01-02 03:04:05.1234567", "2024-01-02 03:04:05.1234567 +07:00", "2024-01-02 03:04:05.123", "2024-01-02 03:04:00", "ไทย", "0xDEAD", "<a>ก</a>", "ข",
        ];
        let got = r[0].0.rows[0].clone();
        for (i, w) in want.iter().enumerate() {
            assert_eq!(got[i].as_deref(), Some(*w), "column {i}");
        }
        assert_eq!(got[want.len()], None);
        // A transaction rolled back leaves nothing.
        c.begin().unwrap();
        c.execute("INSERT INTO #t VALUES (3, @P1, NULL)", &[Some("x")], 0).unwrap();
        c.rollback().unwrap();
        assert_eq!(c.query("SELECT COUNT(*) FROM #t", 10).unwrap()[0].0.rows[0][0], s("2"));
        // The catalog.
        let _ = c.query("DROP TABLE IF EXISTS phai_tds_test", 0);
        c.query("CREATE TABLE phai_tds_test (id int NOT NULL PRIMARY KEY, name nvarchar(100) NULL, amount decimal(10,2) NULL, note nvarchar(max) NULL)", 0).unwrap();
        c.query("INSERT INTO phai_tds_test VALUES (1, N'ก', 1.5, NULL), (2, N'ข', 2.5, NULL), (3, N'ค', NULL, NULL)", 0).unwrap();
        assert!(c.databases().is_ok());
        assert!(c.tables(&database).unwrap().contains(&("phai_tds_test".to_string(), false)));
        let cols: Vec<(String, String, bool, String)> = c.columns(&database, "phai_tds_test").unwrap().into_iter().map(|c| (c.name, c.ty, c.nullable, c.key)).collect();
        assert_eq!(cols[0], ("id".into(), "int".into(), false, "PRI".into()));
        assert_eq!(cols[1].1, "nvarchar(100)");
        assert_eq!(cols[2].1, "decimal(10,2)");
        assert_eq!(cols[3].1, "nvarchar(max)");
        let (rows, cut) = c.rows(&database, "phai_tds_test", 2).unwrap();
        assert_eq!((rows.rows.len(), cut), (2, true));
        let plan = c.plan("SELECT * FROM phai_tds_test WHERE id = 2").unwrap();
        assert!(plan.iter().any(|(d, _)| *d > 0), "{plan:?}");
        assert_eq!(c.query("SELECT 1", 10).unwrap()[0].0.rows[0][0], s("1"));
        c.query("DROP TABLE phai_tds_test", 0).unwrap();
        // Errors carry their number and line; the wrong password its own.
        assert!(c.query("SELECT 1\nSELECT * FROM no_such_table", 10).unwrap_err().contains("Msg 208, Level 16"));
        assert!(login("not the password", false).err().unwrap().contains("Msg 18456"));
        // Full encryption.
        let mut e = login(&password, true).unwrap();
        assert_eq!(e.query("SELECT N'ทดสอบ'", 10).unwrap()[0].0.rows[0][0], s("ทดสอบ"));
    }
}
