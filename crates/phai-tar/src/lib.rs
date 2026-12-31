//! `phai-tar`: POSIX ustar archives, written from the standard (POSIX.1-2017, the `pax`
//! utility, "ustar Interchange Format").
//!
//! A ustar archive is 512-byte blocks: for each member a header block, then its data padded to a
//! whole block; at the end two blocks of zeros. Header fields are fixed-width; numbers are octal
//! text. [`Writer`] and [`Reader`] stream, so a member of any size passes through in pieces.
//! Names stay bytes here: what a name may be is the caller's rule (`phai-backup` has one).
//!
//! Limits of ustar, kept on purpose so every tar can read Phai's archives: a name is at most
//! 100 bytes, or a prefix of at most 155 and a name of at most 100 split at a `/`; a link target
//! at most 100; a member's size under 8 GiB (11 octal digits).
//!
//! [`Reader::of_others`] also reads what other tars write for longer names: GNU's `L` and `K` members and the standard's own
//! pax headers (`x`, `g`; "pax Extended Header"). Phai's own archives (a backup) are read by [`Reader::new`], which refuses them.
//! [`Writer::header_for_others`] writes any name, size and number so (`L`, `K`, and numbers in base 256), as every tar today reads them.

#![forbid(unsafe_code)]

use std::io::{self, Read, Write};

pub const BLOCK: usize = 512;
/// The largest size a header can hold: 11 octal digits.
pub const MAX_SIZE: u64 = 0o77777777777;

/// What a member is (the header's `typeflag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `'0'` (or NUL, from old archives).
    File,
    /// `'1'`: a hard link to an earlier member, named in `link`.
    HardLink,
    /// `'2'`
    Symlink,
    /// `'5'`
    Directory,
    /// Anything else (`'3'` character device, `'4'` block device, `'6'` FIFO, `'7'`, extensions).
    Other(u8),
}

impl Kind {
    fn flag(self) -> u8 {
        match self {
            Kind::File => b'0',
            Kind::HardLink => b'1',
            Kind::Symlink => b'2',
            Kind::Directory => b'5',
            Kind::Other(f) => f,
        }
    }

    fn from_flag(f: u8) -> Kind {
        match f {
            b'0' | 0 => Kind::File,
            b'1' => Kind::HardLink,
            b'2' => Kind::Symlink,
            b'5' => Kind::Directory,
            other => Kind::Other(other),
        }
    }
}

/// One member's header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// The full name (prefix and name joined with `/`); a directory's ends in `/` by custom.
    pub path: Vec<u8>,
    pub kind: Kind,
    /// Permission bits (07777).
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    /// Bytes of data that follow; 0 for anything but a file.
    pub size: u64,
    /// Seconds since 1970-01-01 UTC.
    pub mtime: u64,
    /// A link's target.
    pub link: Vec<u8>,
    pub uname: Vec<u8>,
    pub gname: Vec<u8>,
    /// A device's major and minor number; 0 for the rest.
    pub dev: (u32, u32),
}

impl Header {
    /// A header with zeros and empty names, to fill in.
    pub fn new(path: impl Into<Vec<u8>>, kind: Kind) -> Header {
        Header { path: path.into(), kind, mode: 0o644, uid: 0, gid: 0, size: 0, mtime: 0, link: vec![], uname: vec![], gname: vec![], dev: (0, 0) }
    }
}

/// Why a header could not be written or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TarError {
    /// The name does not fit ustar's name and prefix fields.
    NameTooLong(Vec<u8>),
    LinkTooLong(Vec<u8>),
    /// A NUL byte in a name, which no header can hold.
    NulInName(Vec<u8>),
    TooBig(u64),
    /// A header block whose checksum does not match its bytes.
    BadChecksum { stored: u64, counted: u64 },
    /// A numeric field that is not octal.
    BadNumber(&'static str),
    /// Not `ustar` in the magic field.
    NotUstar,
    /// The archive ended inside a member or before its two zero blocks.
    Truncated,
}

impl std::fmt::Display for TarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        match self {
            TarError::NameTooLong(n) => write!(f, "name too long for ustar ({} bytes): {}", n.len(), s(n)),
            TarError::LinkTooLong(n) => write!(f, "link target too long for ustar ({} bytes): {}", n.len(), s(n)),
            TarError::NulInName(n) => write!(f, "NUL byte in a name: {}", s(n)),
            TarError::TooBig(n) => write!(f, "{n} bytes is more than ustar can hold ({MAX_SIZE})"),
            TarError::BadChecksum { stored, counted } => write!(f, "header checksum {stored:o} but the bytes sum to {counted:o}"),
            TarError::BadNumber(field) => write!(f, "the {field} field is not an octal number"),
            TarError::NotUstar => write!(f, "not a ustar header"),
            TarError::Truncated => write!(f, "the archive ends too early"),
        }
    }
}

impl std::error::Error for TarError {}

impl From<TarError> for io::Error {
    fn from(e: TarError) -> io::Error {
        let kind = match e {
            TarError::Truncated => io::ErrorKind::UnexpectedEof,
            TarError::NameTooLong(_) | TarError::LinkTooLong(_) | TarError::NulInName(_) | TarError::TooBig(_) => io::ErrorKind::InvalidInput,
            _ => io::ErrorKind::InvalidData,
        };
        io::Error::new(kind, e)
    }
}

/// `n` as `width - 1` octal digits with leading zeros, then NUL.
fn put_octal(field: &mut [u8], n: u64) -> bool {
    let digits = field.len() - 1;
    let text = format!("{n:0digits$o}");
    if text.len() > digits {
        return false;
    }
    field[..digits].copy_from_slice(text.as_bytes());
    field[digits] = 0;
    true
}

fn put_bytes(field: &mut [u8], b: &[u8]) {
    field[..b.len()].copy_from_slice(b);
}

/// Splits `path` into ustar's (prefix, name): the name alone when it fits, else at the last `/`
/// that leaves a prefix of at most 155 bytes and a name of 1 to 100.
pub fn split_name(path: &[u8]) -> Option<(&[u8], &[u8])> {
    if path.len() <= 100 {
        return Some((&path[..0], path));
    }
    // A directory's trailing '/' stays with the name.
    let search_end = if path.ends_with(b"/") { path.len() - 1 } else { path.len() };
    (0..search_end).rev().filter(|&i| path[i] == b'/').find_map(|i| {
        let (prefix, name) = (&path[..i], &path[i + 1..]);
        (prefix.len() <= 155 && !name.is_empty() && name.len() <= 100).then_some((prefix, name))
    })
}

/// A number too large for its field's octal digits: base 256, the first bit set (GNU's, read by every tar today).
fn put_number(field: &mut [u8], n: u64) {
    if !put_octal(field, n) {
        field.fill(0);
        let (len, b) = (field.len(), n.to_be_bytes());
        let k = b.len().min(len);
        field[len - k..].copy_from_slice(&b[b.len() - k..]);
        field[0] |= 0x80;
    }
}

/// The 512 bytes of `h`'s header block.
pub fn encode_header(h: &Header) -> Result<[u8; BLOCK], TarError> {
    if h.path.contains(&0) || h.link.contains(&0) {
        return Err(TarError::NulInName(h.path.clone()));
    }
    let (prefix, name) = split_name(&h.path).ok_or_else(|| TarError::NameTooLong(h.path.clone()))?;
    if h.link.len() > 100 {
        return Err(TarError::LinkTooLong(h.link.clone()));
    }
    if h.size > MAX_SIZE {
        return Err(TarError::TooBig(h.size));
    }
    let mut b = [0u8; BLOCK];
    put_bytes(&mut b[0..100], name);
    let ok = put_octal(&mut b[100..108], (h.mode & 0o7777) as u64)
        & put_octal(&mut b[108..116], h.uid as u64)
        & put_octal(&mut b[116..124], h.gid as u64)
        & put_octal(&mut b[124..136], h.size)
        & put_octal(&mut b[136..148], h.mtime);
    if !ok {
        // uid/gid over 2097151 or a time after 2242: ustar cannot hold them.
        return Err(TarError::BadNumber("uid, gid or mtime"));
    }
    b[156] = h.kind.flag();
    put_bytes(&mut b[157..257], &h.link);
    b[257..263].copy_from_slice(b"ustar\0");
    b[263..265].copy_from_slice(b"00");
    put_bytes(&mut b[265..297], &h.uname[..h.uname.len().min(31)]);
    put_bytes(&mut b[297..329], &h.gname[..h.gname.len().min(31)]);
    if !(put_octal(&mut b[329..337], h.dev.0 as u64) & put_octal(&mut b[337..345], h.dev.1 as u64)) {
        return Err(TarError::BadNumber("device"));
    }
    put_bytes(&mut b[345..500], prefix);
    seal(&mut b);
    Ok(b)
}

/// The checksum: every byte summed with the checksum field counted as eight spaces; written as six octal digits, NUL,
/// space (the form every tar reads).
fn seal(b: &mut [u8; BLOCK]) {
    b[148..156].copy_from_slice(b"        ");
    let sum: u64 = b.iter().map(|&x| x as u64).sum();
    b[148..154].copy_from_slice(format!("{sum:06o}").as_bytes());
    b[154] = 0;
    b[155] = b' ';
}

/// A field's bytes up to its first NUL.
fn text(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&c| c == 0).unwrap_or(field.len())]
}

/// An octal field: leading spaces, digits, then NUL or space (or the field's end).
fn octal(field: &[u8], name: &'static str) -> Result<u64, TarError> {
    let mut n: u64 = 0;
    let mut seen = false;
    for &c in field.iter().skip_while(|&&c| c == b' ') {
        match c {
            b'0'..=b'7' => {
                n = n.checked_mul(8).ok_or(TarError::BadNumber(name))? + (c - b'0') as u64;
                seen = true;
            }
            0 | b' ' => break,
            _ => return Err(TarError::BadNumber(name)),
        }
    }
    if !seen && field.first().is_some_and(|&c| c != 0) {
        return Err(TarError::BadNumber(name));
    }
    Ok(n)
}

/// Reads one header block: `None` for a block of zeros (the archive's end).
pub fn decode_header(b: &[u8; BLOCK]) -> Result<Option<Header>, TarError> {
    decode(b, false)
}

/// `others`: numbers may be in base 256 too, times before 1970 (0 here) among them.
fn decode(b: &[u8; BLOCK], others: bool) -> Result<Option<Header>, TarError> {
    let octal = |field: &[u8], name: &'static str| match field[0] {
        0x80 if others => field[1..].iter().try_fold(0u64, |n, c| n.checked_mul(256).map(|n| n + *c as u64)).ok_or(TarError::BadNumber(name)),
        0xff if others && name == "mtime" => Ok(0),
        _ => octal(field, name),
    };
    let small = |n: u64, name: &'static str| u32::try_from(n).map_err(|_| TarError::BadNumber(name));
    if b.iter().all(|&x| x == 0) {
        return Ok(None);
    }
    let stored = octal(&b[148..156], "chksum")?;
    let counted: u64 = b.iter().enumerate().map(|(i, &x)| if (148..156).contains(&i) { b' ' as u64 } else { x as u64 }).sum();
    if stored != counted {
        return Err(TarError::BadChecksum { stored, counted });
    }
    if &b[257..262] != b"ustar" {
        return Err(TarError::NotUstar);
    }
    let name = text(&b[0..100]);
    let prefix = text(&b[345..500]);
    let mut path = Vec::with_capacity(prefix.len() + 1 + name.len());
    if !prefix.is_empty() {
        path.extend_from_slice(prefix);
        path.push(b'/');
    }
    path.extend_from_slice(name);
    let kind = Kind::from_flag(b[156]);
    let size = octal(&b[124..136], "size")?;
    Ok(Some(Header {
        path,
        kind,
        mode: octal(&b[100..108], "mode")? as u32,
        uid: small(octal(&b[108..116], "uid")?, "uid")?,
        gid: small(octal(&b[116..124], "gid")?, "gid")?,
        // Only files (and contiguous files, '7') carry data; for the rest the size field means nothing.
        size: if matches!(kind, Kind::File | Kind::Other(b'7')) { size } else { 0 },
        mtime: octal(&b[136..148], "mtime")?,
        link: text(&b[157..257]).to_vec(),
        uname: text(&b[265..297]).to_vec(),
        gname: text(&b[297..329]).to_vec(),
        dev: if matches!(kind, Kind::Other(b'3' | b'4')) { (small(octal(&b[329..337], "device")?, "device")?, small(octal(&b[337..345], "device")?, "device")?) } else { (0, 0) },
    }))
}

fn pad_of(size: u64) -> usize {
    ((BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64) as usize
}

/// Writes an archive member by member: [`Writer::header`], then exactly `size` bytes through
/// `Write`, then the next header or [`Writer::finish`].
pub struct Writer<W: Write> {
    out: W,
    /// Data bytes the current member still owes.
    owed: u64,
    pad: usize,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W) -> Writer<W> {
        Writer { out, owed: 0, pad: 0 }
    }

    fn close_member(&mut self) -> io::Result<()> {
        if self.owed != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the member still owes {} bytes of data", self.owed)));
        }
        if self.pad > 0 {
            self.out.write_all(&[0u8; BLOCK][..self.pad])?;
            self.pad = 0;
        }
        Ok(())
    }

    pub fn header(&mut self, h: &Header) -> io::Result<()> {
        self.close_member()?;
        let block = encode_header(h)?;
        self.out.write_all(&block)?;
        let size = if h.kind == Kind::File { h.size } else { 0 };
        self.owed = size;
        self.pad = pad_of(size);
        Ok(())
    }

    /// As [`Writer::header`], for a name of any length, a file of any size, any owner's number.
    pub fn header_for_others(&mut self, h: &Header) -> io::Result<()> {
        if h.path.contains(&0) || h.link.contains(&0) {
            return Err(TarError::NulInName(h.path.clone()).into());
        }
        self.close_member()?;
        let mut short = h.clone();
        if h.link.len() > 100 {
            self.beside(b'K', &h.link)?;
            short.link.truncate(100);
        }
        if split_name(&h.path).is_none() {
            self.beside(b'L', &h.path)?;
            short.path.truncate(100);
        }
        (short.size, short.uid, short.gid, short.mtime) = (0, 0, 0, 0);
        let mut b = encode_header(&short)?;
        let size = if h.kind == Kind::File { h.size } else { 0 };
        put_number(&mut b[108..116], h.uid as u64);
        put_number(&mut b[116..124], h.gid as u64);
        put_number(&mut b[124..136], size);
        put_number(&mut b[136..148], h.mtime);
        seal(&mut b);
        self.out.write_all(&b)?;
        self.owed = size;
        self.pad = pad_of(size);
        Ok(())
    }

    /// GNU's member that holds the next one's long name (`L`) or link (`K`).
    fn beside(&mut self, what: u8, name: &[u8]) -> io::Result<()> {
        let mut h = Header::new(&b"././@LongLink"[..], Kind::Other(what));
        h.size = name.len() as u64 + 1;
        self.out.write_all(&encode_header(&h)?)?;
        self.out.write_all(name)?;
        self.out.write_all(&[0; BLOCK][..1 + pad_of(h.size)])
    }

    /// A whole member whose data is in memory.
    pub fn member(&mut self, h: &Header, data: &[u8]) -> io::Result<()> {
        let mut h = h.clone();
        h.size = data.len() as u64;
        self.header(&h)?;
        self.write_all(data)
    }

    /// The two zero blocks; gives the output back.
    pub fn finish(mut self) -> io::Result<W> {
        self.close_member()?;
        self.out.write_all(&[0u8; 2 * BLOCK])?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.owed {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "more data than the header's size"));
        }
        let n = self.out.write(buf)?;
        self.owed -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Reads an archive member by member: [`Reader::next_header`], then the member's data through
/// `Read` (what is not read is skipped at the next header).
pub struct Reader<R: Read> {
    input: R,
    left: u64,
    pad: usize,
    done: bool,
    others: bool,
}

/// The most a name written beside its header may take: far over any system's longest path.
const BESIDE: u64 = 64 << 10;

impl<R: Read> Reader<R> {
    pub fn new(input: R) -> Reader<R> {
        Reader { input, left: 0, pad: 0, done: false, others: false }
    }

    /// For archives other programs made: names of any length, however they are written.
    pub fn of_others(input: R) -> Reader<R> {
        Reader { others: true, ..Reader::new(input) }
    }

    /// The bytes of a member that only tells of the next one.
    fn beside(&mut self, block: &[u8; BLOCK]) -> io::Result<Vec<u8>> {
        let size = octal(&block[124..136], "size")?;
        if size > BESIDE {
            return Err(TarError::TooBig(size).into());
        }
        let mut b = vec![0; size as usize + pad_of(size)];
        self.input.read_exact(&mut b).map_err(|_| io::Error::from(TarError::Truncated))?;
        b.truncate(size as usize);
        Ok(b)
    }

    /// The input, to read what follows the archive's end (a sealed backup checks its own end there).
    pub fn into_inner(self) -> R {
        self.input
    }

    fn skip(&mut self, mut n: u64) -> io::Result<()> {
        let mut buf = [0u8; 8192];
        while n > 0 {
            let want = n.min(buf.len() as u64) as usize;
            let got = self.input.read(&mut buf[..want])?;
            if got == 0 {
                return Err(TarError::Truncated.into());
            }
            n -= got as u64;
        }
        Ok(())
    }

    /// The next member's header; `None` at the end of the archive.
    pub fn next_header(&mut self) -> io::Result<Option<Header>> {
        let (mut path, mut link, mut size) = (None, None, None);
        // A run of members that only tell of the next one ends somewhere: two of GNU's and two of pax's are the most there is use for.
        for _ in 0..5 {
            let Some((mut h, block)) = self.one_header()? else { return Ok(None) };
            match h.kind {
                Kind::Other(b'L') if self.others => path = Some(text(&self.beside(&block)?).to_vec()),
                Kind::Other(b'K') if self.others => link = Some(text(&self.beside(&block)?).to_vec()),
                Kind::Other(b'g') if self.others => drop(self.beside(&block)?),
                Kind::Other(b'x') if self.others => {
                    for (key, value) in records(&self.beside(&block)?)? {
                        match &key[..] {
                            b"path" => path = Some(value),
                            b"linkpath" => link = Some(value),
                            b"size" => size = Some(std::str::from_utf8(&value).ok().and_then(|v| v.parse().ok()).ok_or(TarError::BadNumber("size"))?),
                            _ => {}
                        }
                    }
                }
                kind => {
                    h.path = path.unwrap_or(h.path);
                    h.link = link.unwrap_or(h.link);
                    if let (Kind::File, Some(n)) = (kind, size) {
                        h.size = n;
                    }
                    if h.path.contains(&0) || h.link.contains(&0) {
                        return Err(TarError::NulInName(h.path).into());
                    }
                    self.left = h.size;
                    self.pad = pad_of(h.size);
                    return Ok(Some(h));
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "headers that tell of no member"))
    }

    fn one_header(&mut self) -> io::Result<Option<(Header, [u8; BLOCK])>> {
        if self.done {
            return Ok(None);
        }
        let rest = self.left + self.pad as u64;
        self.skip(rest)?;
        self.left = 0;
        self.pad = 0;
        let mut block = [0u8; BLOCK];
        self.input.read_exact(&mut block).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { TarError::Truncated.into() } else { e })?;
        match decode(&block, self.others)? {
            // some tars end with one zero block, or with none after it that is whole
            None if self.others => {
                self.done = true;
                Ok(None)
            }
            None => {
                // The end is two zero blocks; the second is read so a cut archive is noticed.
                self.input.read_exact(&mut block).map_err(|_| io::Error::from(TarError::Truncated))?;
                if block.iter().any(|&x| x != 0) {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "a lone zero block inside the archive"));
                }
                self.done = true;
                Ok(None)
            }
            Some(mut h) => {
                // GNU's own header ("ustar  ") has times where the standard's has the name's beginning.
                if self.others && &block[257..265] == b"ustar  \0" {
                    h.path = text(&block[0..100]).to_vec();
                }
                Ok(Some((h, block)))
            }
        }
    }
}

/// A pax header's records: "LENGTH KEY=VALUE\n", the length counting all of itself.
fn records(mut b: &[u8]) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let mut all = vec![];
    while !b.is_empty() {
        let one = (|| {
            let space = b.iter().take(12).position(|&c| c == b' ')?;
            let long: usize = std::str::from_utf8(&b[..space]).ok()?.parse().ok()?;
            let record = b.get(space + 1..long)?.strip_suffix(b"\n")?;
            let equals = record.iter().position(|&c| c == b'=')?;
            b = &b[long..];
            Some((record[..equals].to_vec(), record[equals + 1..].to_vec()))
        })();
        all.push(one.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a pax header that cannot be read"))?);
    }
    Ok(all)
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(self.left) as usize;
        let n = self.input.read(&mut buf[..want])?;
        if n == 0 {
            return Err(TarError::Truncated.into());
        }
        self.left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made on Windows by bsdtar 3.8.9 (libarchive), the reference:
    /// `tar --format ustar --uid 0 --gid 0 --uname root --gname root -cf x.tar hello.txt dir`
    /// with hello.txt = "hello, phai\n" and an empty dir/empty.
    const BSDTAR: &[u8] = include_bytes!("../testdata/bsdtar-ustar.tar");

    fn all(bytes: &[u8]) -> Vec<(Header, Vec<u8>)> {
        let mut r = Reader::new(bytes);
        let mut out = vec![];
        while let Some(h) = r.next_header().unwrap() {
            let mut data = vec![];
            r.read_to_end(&mut data).unwrap();
            out.push((h, data));
        }
        out
    }

    #[test]
    fn reads_what_the_reference_wrote() {
        let m = all(BSDTAR);
        let names: Vec<&[u8]> = m.iter().map(|(h, _)| h.path.as_slice()).collect();
        assert_eq!(names, [&b"hello.txt"[..], b"dir/", b"dir/empty"]);
        let (h, data) = &m[0];
        assert_eq!((h.kind, h.size, h.mode, h.uid, h.gid), (Kind::File, 12, 0o666, 0, 0));
        assert_eq!((h.uname.as_slice(), h.gname.as_slice()), (&b"root"[..], &b"root"[..]));
        assert_eq!(data, b"hello, phai\n");
        assert_eq!((m[1].0.kind, m[1].0.mode), (Kind::Directory, 0o777));
        assert_eq!((m[2].0.kind, m[2].0.size), (Kind::File, 0));
        // its checksum field ends NUL space, its mode field space NUL: both forms are read
        assert_eq!(&BSDTAR[148..156], b"012707\0 ");
    }

    #[test]
    fn our_headers_check_as_the_reference_counts() {
        // Re-encode the reference's members: the checksum we write is the sum it would count.
        for (h, _) in all(BSDTAR) {
            let b = encode_header(&h).unwrap();
            assert_eq!(decode_header(&b).unwrap().unwrap(), h);
        }
        // The reference's own block, our encoding: the same bytes but the numeric fields' form.
        let ours = encode_header(&all(BSDTAR)[0].0).unwrap();
        for range in [0..100, 156..157, 257..265, 265..329, 345..500] {
            assert_eq!(&ours[range.clone()], &BSDTAR[range.clone()], "{range:?}");
        }
    }

    #[test]
    fn a_round_trip() {
        let mut w = Writer::new(Vec::new());
        let mut d = Header::new("etc/", Kind::Directory);
        d.mode = 0o755;
        d.mtime = 1_764_633_600;
        w.header(&d).unwrap();
        let mut f = Header::new("etc/ไผ่.txt", Kind::File);
        f.mode = 0o600;
        f.uid = 1000;
        f.gid = 100;
        f.uname = b"rung".to_vec();
        let body: Vec<u8> = (0..1300u32).map(|i| i as u8).collect();
        w.member(&f, &body).unwrap();
        let mut l = Header::new("etc/localtime", Kind::Symlink);
        l.link = b"/usr/share/zoneinfo/Asia/Bangkok".to_vec();
        w.header(&l).unwrap();
        w.member(&Header::new("empty", Kind::File), b"").unwrap();
        let bytes = w.finish().unwrap();
        // 4 headers + 3 data blocks (1300 bytes) + 2 end blocks
        assert_eq!(bytes.len(), 9 * BLOCK);
        let m = all(&bytes);
        assert_eq!(m.len(), 4);
        assert_eq!(m[0].0, d);
        assert_eq!(m[1].0, Header { size: 1300, ..f });
        assert_eq!(m[1].1, body);
        assert_eq!(m[2].0, l);
        assert_eq!(m[3].1, b"");
    }

    #[test]
    fn long_names_split_at_a_slash() {
        let long = format!("home/{}/{}", "ก".repeat(40), "x".repeat(90)); // 5 + 120 + 1 + 90 bytes
        let (prefix, name) = split_name(long.as_bytes()).unwrap();
        assert_eq!(name, "x".repeat(90).as_bytes());
        assert_eq!(prefix.len(), 125);
        let mut w = Writer::new(Vec::new());
        w.member(&Header::new(long.clone(), Kind::File), b"1").unwrap();
        let m = all(&w.finish().unwrap());
        assert_eq!(m[0].0.path, long.as_bytes());
        // no slash where it would fit: refused, never cut
        let e = encode_header(&Header::new("y".repeat(101), Kind::File)).unwrap_err();
        assert!(matches!(e, TarError::NameTooLong(_)));
        let e = encode_header(&Header::new(format!("{}/{}", "a".repeat(160), "b".repeat(20)), Kind::File)).unwrap_err();
        assert!(matches!(e, TarError::NameTooLong(_)));
        assert!(matches!(encode_header(&Header::new("a\0b", Kind::File)), Err(TarError::NulInName(_))));
        let mut big = Header::new("big", Kind::File);
        big.size = MAX_SIZE + 1;
        assert_eq!(encode_header(&big), Err(TarError::TooBig(MAX_SIZE + 1)));
    }

    #[test]
    fn damage_is_noticed() {
        let mut w = Writer::new(Vec::new());
        w.member(&Header::new("a", Kind::File), b"hello").unwrap();
        let good = w.finish().unwrap();
        // one bit of the header changed
        let mut bad = good.clone();
        bad[0] ^= 1;
        let e = Reader::new(bad.as_slice()).next_header().unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        // cut inside the data, and cut before the end blocks
        let mut r = Reader::new(&good[..BLOCK + 3]);
        r.next_header().unwrap();
        let mut data = vec![];
        assert_eq!(r.read_to_end(&mut data).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let mut r = Reader::new(&good[..2 * BLOCK]);
        r.next_header().unwrap();
        assert_eq!(r.next_header().unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        // writing fewer or more bytes than the header said
        let mut w = Writer::new(Vec::new());
        let mut h = Header::new("a", Kind::File);
        h.size = 3;
        w.header(&h).unwrap();
        assert!(w.write_all(b"1234").is_err());
        w.write_all(b"12").unwrap();
        assert!(w.finish().is_err());
    }

    /// Made by Python's tarfile (testdata/others.py): the same three members in GNU's way and in pax's, names of 150 letters of Thai and
    /// a link of 150.
    #[test]
    fn long_names_of_other_tars_are_read_when_asked_for() {
        for bytes in [&include_bytes!("../testdata/gnu-long.tar")[..], include_bytes!("../testdata/pax-long.tar")] {
            let mut r = Reader::of_others(bytes);
            let name = format!("dir/{}/x", "ก".repeat(150));
            let h = r.next_header().unwrap().unwrap();
            assert_eq!((String::from_utf8(h.path).unwrap(), h.kind, h.size), (name.clone(), Kind::File, 6));
            let mut data = vec![];
            r.read_to_end(&mut data).unwrap();
            assert_eq!(data, b"hello\n");
            let h = r.next_header().unwrap().unwrap();
            assert_eq!((h.path, h.kind, h.link), (b"link".to_vec(), Kind::Symlink, name.into_bytes()));
            let h = r.next_header().unwrap().unwrap();
            assert_eq!((h.path, h.size, h.link.len()), (b"short".to_vec(), 0, 0));
            assert!(r.next_header().unwrap().is_none());
            // Phai's own reader does not take them, and no cut makes a panic.
            assert!((|| { let mut r = Reader::new(bytes); while r.next_header()?.is_some() {} io::Result::Ok(()) })().is_err());
            for n in (0..bytes.len()).step_by(37) {
                let mut r = Reader::of_others(&bytes[..n]);
                while let Ok(Some(_)) = r.next_header() {}
            }
        }
        for wrong in ["9 a=b\n", "x", "5 a=b\n6 c=d\n", "3 \n", "99999999999 a=b\n"] {
            assert!(records(wrong.as_bytes()).is_err(), "{wrong}");
        }
    }

    /// Any name, link, size, owner and device written for other tars comes back the same, and Phai's strict reader never takes it for a member.
    #[test]
    fn anything_goes_when_written_for_others() {
        for n in [1, 99, 100, 101, 255, 256, 511, 512, 513, 5000] {
            let mut w = Writer::new(Vec::new());
            let mut h = Header::new(vec![b'n'; n], Kind::HardLink);
            (h.link, h.uid, h.gid, h.mtime) = (vec![b'l'; n], 4_000_000_000, 2_097_152, 1 << 34);
            w.header_for_others(&h).unwrap();
            let mut f = Header::new(vec![b'f'; n], Kind::File);
            f.size = 3;
            w.header_for_others(&f).unwrap();
            w.write_all(b"abc").unwrap();
            let mut d = Header::new(&b"dev"[..], Kind::Other(b'3'));
            d.dev = (1, 5);
            w.header_for_others(&d).unwrap();
            let a = w.finish().unwrap();
            let mut r = Reader::of_others(&a[..]);
            assert_eq!([r.next_header().unwrap(), r.next_header().unwrap()], [Some(h), Some(f)], "{n}");
            let mut t = String::new();
            r.read_to_string(&mut t).unwrap();
            assert_eq!((t.as_str(), r.next_header().unwrap(), r.next_header().unwrap()), ("abc", Some(d), None));
            assert!(!matches!(Reader::new(&a[..]).next_header(), Ok(Some(h)) if h.kind == Kind::HardLink), "the strict reader took it");
        }
        // more than eight digits of octal hold: the header alone
        let mut w = Writer::new(Vec::new());
        let mut h = Header::new(&b"big"[..], Kind::File);
        h.size = 9 << 40;
        w.header_for_others(&h).unwrap();
        assert_eq!(Reader::of_others(&w.out[..]).next_header().unwrap(), Some(h));
    }
}
