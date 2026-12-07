//! Shared folders over phai-link (docs/link.md, "โฟลเดอร์ที่แชร์ผ่าน phai-link"): the requests a
//! Desktop sends once its file session is open, and the Server's answers, as bytes.
//!
//! A request: one byte for what, then its fields. Text is a u16 length and UTF-8; numbers are
//! little-endian. An answer: `[0]` and what was asked for, or `[1]` and an errno (Linux's numbers
//! on both sides). Requests go one at a time on a link, so an answer needs no number.
//!
//! What if: a field cut short or longer than the message (refused, never read past the end); a
//! path with `..`, `.`, an empty part, a NUL or a part over 255 bytes (refused by [`parts`]); data
//! over [`MAX_DATA`] (refused); a listing larger than one message (it comes in pages).

/// The most data one read or write carries, so the message stays under phai-link's 65519 bytes.
pub const MAX_DATA: usize = 60 * 1024;
/// The longest path.
pub const MAX_PATH: usize = 4096;

/// What the Desktop asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Stat { path: String },
    /// Entries from the `from`th on (sorted by name), as many as fit.
    List { path: String, from: u32 },
    Read { path: String, at: u64, len: u32 },
    Write { path: String, at: u64, data: Vec<u8> },
    /// A new empty file (refused if there is one).
    Create { path: String, mode: u16 },
    Mkdir { path: String, mode: u16 },
    Unlink { path: String },
    Rmdir { path: String },
    Rename { from: String, to: String },
    Truncate { path: String, size: u64 },
    /// Its time of last change, seconds since 1970.
    Touch { path: String, mtime: i64 },
}

/// What a file or folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attr {
    pub dir: bool,
    pub size: u64,
    pub mtime: i64,
    /// Permission bits (0o7777).
    pub mode: u16,
}

/// The Server's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Done,
    Attr(Attr),
    List { entries: Vec<(String, Attr)>, more: bool },
    Data(Vec<u8>),
    Wrote(u32),
    /// An errno (ENOENT 2, EACCES 13, EEXIST 17, ENOTDIR 20, EISDIR 21, EINVAL 22, ENOSPC 28,
    /// ENOTEMPTY 39, EXDEV 18...).
    Err(i32),
}

pub const ENOENT: i32 = 2;
pub const EIO: i32 = 5;
pub const EACCES: i32 = 13;
pub const EXDEV: i32 = 18;
pub const EINVAL: i32 = 22;
pub const ENAMETOOLONG: i32 = 36;

/// The parts of a path in a share (`แชร์/โฟลเดอร์/ไฟล์`); the first is the share. None for a path
/// that could leave where it points (`..`, `.`, an empty part, a NUL, a part over 255 bytes).
pub fn parts(path: &str) -> Option<Vec<&str>> {
    if path.len() > MAX_PATH {
        return None;
    }
    let p: Vec<&str> = path.split('/').collect();
    let ok = p.iter().all(|s| !s.is_empty() && *s != "." && *s != ".." && s.len() <= 255 && !s.contains('\0'));
    ok.then_some(p)
}

fn put_text(out: &mut Vec<u8>, t: &str) {
    let b = t.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    out.extend_from_slice(&(n as u16).to_le_bytes());
    out.extend_from_slice(&b[..n]);
}

/// Reads fields from a message, never past its end.
struct Take<'a>(&'a [u8]);

impl<'a> Take<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        String::from_utf8(self.bytes(n)?.to_vec()).ok()
    }
    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
    fn done(&self) -> bool {
        self.0.is_empty()
    }
}

impl Op {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Op::Stat { path } => {
                o.push(1);
                put_text(&mut o, path);
            }
            Op::List { path, from } => {
                o.push(2);
                put_text(&mut o, path);
                o.extend_from_slice(&from.to_le_bytes());
            }
            Op::Read { path, at, len } => {
                o.push(3);
                put_text(&mut o, path);
                o.extend_from_slice(&at.to_le_bytes());
                o.extend_from_slice(&len.to_le_bytes());
            }
            Op::Write { path, at, data } => {
                o.push(4);
                put_text(&mut o, path);
                o.extend_from_slice(&at.to_le_bytes());
                o.extend_from_slice(data);
            }
            Op::Create { path, mode } | Op::Mkdir { path, mode } => {
                o.push(if matches!(self, Op::Create { .. }) { 5 } else { 6 });
                put_text(&mut o, path);
                o.extend_from_slice(&mode.to_le_bytes());
            }
            Op::Unlink { path } | Op::Rmdir { path } => {
                o.push(if matches!(self, Op::Unlink { .. }) { 7 } else { 8 });
                put_text(&mut o, path);
            }
            Op::Rename { from, to } => {
                o.push(9);
                put_text(&mut o, from);
                put_text(&mut o, to);
            }
            Op::Truncate { path, size } => {
                o.push(10);
                put_text(&mut o, path);
                o.extend_from_slice(&size.to_le_bytes());
            }
            Op::Touch { path, mtime } => {
                o.push(11);
                put_text(&mut o, path);
                o.extend_from_slice(&mtime.to_le_bytes());
            }
        }
        o
    }

    pub fn decode(m: &[u8]) -> Option<Op> {
        let mut t = Take(m);
        let op = match t.u8()? {
            1 => Op::Stat { path: t.text()? },
            2 => Op::List { path: t.text()?, from: t.u32()? },
            3 => Op::Read { path: t.text()?, at: t.u64()?, len: t.u32()? },
            4 => {
                let (path, at) = (t.text()?, t.u64()?);
                let data = t.rest().to_vec();
                if data.len() > MAX_DATA {
                    return None;
                }
                Op::Write { path, at, data }
            }
            5 => Op::Create { path: t.text()?, mode: t.u16()? },
            6 => Op::Mkdir { path: t.text()?, mode: t.u16()? },
            7 => Op::Unlink { path: t.text()? },
            8 => Op::Rmdir { path: t.text()? },
            9 => Op::Rename { from: t.text()?, to: t.text()? },
            10 => Op::Truncate { path: t.text()?, size: t.u64()? },
            11 => Op::Touch { path: t.text()?, mtime: t.u64()? as i64 },
            _ => return None,
        };
        t.done().then_some(op)
    }
}

fn put_attr(o: &mut Vec<u8>, a: &Attr) {
    o.push(a.dir as u8);
    o.extend_from_slice(&a.size.to_le_bytes());
    o.extend_from_slice(&a.mtime.to_le_bytes());
    o.extend_from_slice(&a.mode.to_le_bytes());
}

fn take_attr(t: &mut Take) -> Option<Attr> {
    Some(Attr { dir: t.u8()? != 0, size: t.u64()?, mtime: t.u64()? as i64, mode: t.u16()? })
}

/// Bytes an entry takes in a listing.
pub fn entry_len(name: &str) -> usize {
    2 + name.len() + 19
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = vec![0];
        match self {
            Reply::Done => {}
            Reply::Attr(a) => put_attr(&mut o, a),
            Reply::List { entries, more } => {
                o.push(*more as u8);
                o.extend_from_slice(&(entries.len() as u32).to_le_bytes());
                for (n, a) in entries {
                    put_text(&mut o, n);
                    put_attr(&mut o, a);
                }
            }
            Reply::Data(d) => o.extend_from_slice(d),
            Reply::Wrote(n) => o.extend_from_slice(&n.to_le_bytes()),
            Reply::Err(e) => {
                o[0] = 1;
                o.extend_from_slice(&e.to_le_bytes());
            }
        }
        o
    }

    /// The answer to `op`.
    pub fn decode(op: &Op, m: &[u8]) -> Option<Reply> {
        let mut t = Take(m);
        if t.u8()? == 1 {
            let e = t.u32()? as i32;
            return t.done().then_some(Reply::Err(e));
        }
        let r = match op {
            Op::Stat { .. } => Reply::Attr(take_attr(&mut t)?),
            Op::List { .. } => {
                let more = t.u8()? != 0;
                let n = t.u32()? as usize;
                // each entry is at least 21 bytes: a count larger than the message is a lie
                if n > t.0.len() / 21 {
                    return None;
                }
                let mut entries = Vec::with_capacity(n);
                for _ in 0..n {
                    entries.push((t.text()?, take_attr(&mut t)?));
                }
                Reply::List { entries, more }
            }
            Op::Read { len, .. } => {
                let d = t.rest().to_vec();
                if d.len() > *len as usize {
                    return None;
                }
                Reply::Data(d)
            }
            Op::Write { .. } => Reply::Wrote(t.u32()?),
            _ => Reply::Done,
        };
        t.done().then_some(r)
    }
}

/// As many of `all` from `from` on as fit in one answer; whether more are left.
pub fn page(all: &[(String, Attr)], from: usize) -> (Vec<(String, Attr)>, bool) {
    let mut room = MAX_DATA;
    let mut out = Vec::new();
    for e in all.iter().skip(from) {
        let n = entry_len(&e.0);
        if n > room {
            return (out, true);
        }
        room -= n;
        out.push(e.clone());
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_round_trip() {
        let ops = [
            Op::Stat { path: "เอกสาร/งาน ปี 2569.odt".into() },
            Op::List { path: "Docs".into(), from: 7 },
            Op::Read { path: "Docs/a".into(), at: 5 << 32, len: 4096 },
            Op::Write { path: "Docs/a".into(), at: 3, data: vec![1, 2, 3] },
            Op::Create { path: "Docs/b".into(), mode: 0o644 },
            Op::Mkdir { path: "Docs/c".into(), mode: 0o755 },
            Op::Unlink { path: "Docs/b".into() },
            Op::Rmdir { path: "Docs/c".into() },
            Op::Rename { from: "Docs/a".into(), to: "Docs/ก".into() },
            Op::Truncate { path: "Docs/a".into(), size: 1 << 40 },
            Op::Touch { path: "Docs/a".into(), mtime: -5 },
        ];
        for op in &ops {
            assert_eq!(Op::decode(&op.encode()).as_ref(), Some(op), "{op:?}");
            // cut anywhere: refused, never a panic
            let e = op.encode();
            for n in 0..e.len() {
                if !matches!(op, Op::Write { .. }) || n < e.len() - 3 {
                    assert_eq!(Op::decode(&e[..n]), None, "{op:?} cut at {n}");
                }
            }
        }
        assert_eq!(Op::decode(&[99]), None);
        let mut long = Op::Stat { path: "a".into() }.encode();
        long.push(0);
        assert_eq!(Op::decode(&long), None, "a byte too many");
        let big = Op::Write { path: "a".into(), at: 0, data: vec![0; MAX_DATA + 1] }.encode();
        assert_eq!(Op::decode(&big), None);

        let a = Attr { dir: false, size: 12345, mtime: 1_800_000_000, mode: 0o640 };
        let stat = Op::Stat { path: "x".into() };
        assert_eq!(Reply::decode(&stat, &Reply::Attr(a).encode()), Some(Reply::Attr(a)));
        assert_eq!(Reply::decode(&stat, &Reply::Err(EACCES).encode()), Some(Reply::Err(EACCES)));
        let list = Op::List { path: "x".into(), from: 0 };
        let r = Reply::List { entries: vec![("ก".into(), a), ("b".into(), Attr { dir: true, ..a })], more: true };
        assert_eq!(Reply::decode(&list, &r.encode()), Some(r));
        // a count that cannot be there
        let mut lie = vec![0, 0];
        lie.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Reply::decode(&list, &lie), None);
        let read = Op::Read { path: "x".into(), at: 0, len: 2 };
        assert_eq!(Reply::decode(&read, &Reply::Data(vec![1, 2]).encode()), Some(Reply::Data(vec![1, 2])));
        assert_eq!(Reply::decode(&read, &Reply::Data(vec![1, 2, 3]).encode()), None, "more than asked");
        let write = Op::Write { path: "x".into(), at: 0, data: vec![] };
        assert_eq!(Reply::decode(&write, &Reply::Wrote(9).encode()), Some(Reply::Wrote(9)));
        assert_eq!(Reply::decode(&Op::Unlink { path: "x".into() }, &Reply::Done.encode()), Some(Reply::Done));
    }

    #[test]
    fn paths_that_stay_where_they_point() {
        assert_eq!(parts("Docs/งาน/a.txt"), Some(vec!["Docs", "งาน", "a.txt"]));
        assert_eq!(parts("Docs"), Some(vec!["Docs"]));
        for bad in ["", "/Docs", "Docs/", "Docs//a", "Docs/../etc", "Docs/./a", "..", "Docs/a\0b"] {
            assert_eq!(parts(bad), None, "{bad:?}");
        }
        assert_eq!(parts(&format!("Docs/{}", "ก".repeat(86))), None, "a part of 258 bytes");
        assert_eq!(parts(&"a/".repeat(3000)), None);
    }

    #[test]
    fn a_big_folder_comes_in_pages() {
        let a = Attr::default();
        let all: Vec<(String, Attr)> = (0..100_000).map(|i| (format!("ไฟล์ที่ {i:06}.txt"), a)).collect();
        let (mut from, mut seen, mut pages) = (0, 0, 0);
        loop {
            let (p, more) = page(&all, from);
            assert!(!p.is_empty());
            let r = Reply::List { entries: p.clone(), more };
            assert!(r.encode().len() <= MAX_DATA + 8);
            seen += p.len();
            from += p.len();
            pages += 1;
            if !more {
                break;
            }
        }
        assert_eq!(seen, 100_000);
        assert!(pages < 200, "{pages} pages");
    }
}
