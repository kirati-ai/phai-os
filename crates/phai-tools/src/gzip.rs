//! `gzip`, `gunzip`, `zcat`: RFC 1952 by phai-gzip. The new file is whole and on the disk before the old one goes, with its
//! rights, owner and times.

use super::meta::near;
use super::read::piece;
use super::walk::beside;
use crate::util::*;
use phai_gzip::{GzipReader, PushEncoder, StreamFormat};
use phai_sys::at::{set_rights, O_CREAT, O_EXCL, O_NOFOLLOW, O_RDONLY, O_WRONLY};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, IsTerminal, Read, Write};

const PIECE: usize = 128 * 1024;

/// What is written into it goes on, made small. [`Small::end`] writes the last of it.
pub struct Small<W: Write> {
    enc: PushEncoder,
    out: Vec<u8>,
    pub to: W,
}

impl<W: Write> Small<W> {
    pub fn new(to: W, level: u32) -> io::Result<Small<W>> {
        let enc = PushEncoder::new(StreamFormat::Gzip, level).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Small { enc, out: Vec::new(), to })
    }

    pub fn end(mut self) -> io::Result<W> {
        self.enc.finish(&mut self.out);
        self.to.write_all(&self.out)?;
        self.to.flush()?;
        Ok(self.to)
    }
}

impl<W: Write> Write for Small<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.enc.push(b, &mut self.out);
        if self.out.len() >= 32 * 1024 {
            self.to.write_all(&self.out)?;
            self.out.clear();
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// All of `from` to `to`, made small at `level`, or (None) made whole again. Answers the sizes read and written.
fn pass(from: &mut impl Read, to: &mut impl Write, level: Option<u32>) -> io::Result<(u64, u64)> {
    let mut b = vec![0; PIECE];
    let mut n = 0;
    match level {
        Some(l) => {
            let mut s = Small::new(Counted(to, 0), l)?;
            loop {
                let k = piece(from, &mut b)?;
                if k == 0 {
                    break;
                }
                n += k as u64;
                s.write_all(&b[..k])?;
            }
            Ok((n, s.end()?.1))
        }
        None => {
            let mut r = GzipReader::new(from);
            loop {
                let k = piece(&mut r, &mut b)?;
                if k == 0 {
                    return Ok((r.bytes_used(), n));
                }
                n += k as u64;
                to.write_all(&b[..k])?;
            }
        }
    }
}

struct Counted<'a, W: Write>(&'a mut W, u64);

impl<W: Write> Write for Counted<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.0.write(b)?;
        self.1 += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub fn gzip(args: &[OsString]) -> Result<i32, i32> {
    run("gzip", args)
}
pub fn gunzip(args: &[OsString]) -> Result<i32, i32> {
    run("gunzip", args)
}
pub fn zcat(args: &[OsString]) -> Result<i32, i32> {
    run("zcat", args)
}

fn run(cmd: &'static str, args: &[OsString]) -> Result<i32, i32> {
    let long = &[("stdout", 'c'), ("to-stdout", 'c'), ("decompress", 'd'), ("uncompress", 'd'), ("force", 'f'), ("keep", 'k'), ("no-name", 'n'), ("quiet", 'q'), ("test", 't'), ("verbose", 'v'), ("fast", '1'), ("best", '9')];
    let short = if cmd == "gzip" { "cdfkntqv123456789" } else { "cdfkntqv" };
    let p = options(cmd, args, &Spec { short, long, first: false })?;
    let level = p.last_of("123456789").and_then(|c| c.to_digit(10)).unwrap_or(6);
    let test = p.has('t');
    let back = cmd != "gzip" || p.has('d') || test;
    let level = (!back).then_some(level);
    let to_out = cmd == "zcat" || p.has('c');
    let mut files = p.rest.clone();
    if files.is_empty() {
        files.push("-".into());
    }
    let mut out = Out::new(cmd);
    let mut code = 0;
    for f in &files {
        let name = bytes(f);
        if test || to_out || name == b"-" {
            if !test && !back && !p.has('f') && io::stdout().is_terminal() {
                return Err(usage(cmd, "small files are not written to a terminal (-f to do it)", "ไม่เขียนข้อมูลที่ย่อแล้วลงจอ (ใช้ -f ถ้าต้องการ)"));
            }
            let r = super::read::open(f).and_then(|mut h| {
                if h.metadata()?.is_dir() {
                    return Err(io::Error::from_raw_os_error(21));
                }
                if test { pass(&mut h, &mut io::sink(), None) } else { pass(&mut h, &mut out, level) }
            });
            if let Err(e) = r {
                out.flush();
                say_of(cmd, name, &e);
                code = 1;
            } else if test && p.has('v') {
                say(cmd, &format!("{}: OK", shown(name)));
            }
            continue;
        }
        let new = if !back {
            if name.ends_with(b".gz") && !p.has('f') {
                say(cmd, &format!("{}: is one already (.gz): left as it is", shown(name)));
                code = 1;
                continue;
            }
            [name, b".gz"].concat()
        } else if let Some(n) = name.strip_suffix(b".gz").filter(|n| !last_name(n).is_empty() && !n.ends_with(b"/")) {
            n.to_vec()
        } else if let Some(n) = name.strip_suffix(b".tgz") {
            [n, b".tar"].concat()
        } else {
            say(cmd, &format!("{}: not a name that ends with .gz or .tgz: left as it is", shown(name)));
            code = 1;
            continue;
        };
        match change(f, &os(&new), level, p.has('k'), p.has('f')) {
            Ok((a, b)) if p.has('v') => {
                let (small, whole) = if back { (a, b) } else { (b, a) };
                say(cmd, &format!("{}: {small} of {whole} bytes: {}", shown(name), shown(&new)));
            }
            Ok(_) => {}
            Err(e) => {
                say_of(cmd, if e.kind() == io::ErrorKind::AlreadyExists { &new } else { name }, &e);
                code = 1;
            }
        }
    }
    Ok(out.done(code))
}

/// `from` made into `to`, then taken away.
fn change(from: &OsString, to: &OsString, level: Option<u32>, keep: bool, force: bool) -> io::Result<(u64, u64)> {
    let (dir, name) = beside(from)?;
    // looked at before it is opened: a pipe would be waited for
    let st = dir.stat(&name, true)?;
    if !st.is_file() {
        return Err(if st.is_dir() { io::Error::from_raw_os_error(21) } else { io::Error::other("not a file") });
    }
    let mut f: File = dir.open(&name, O_RDONLY, 0)?;
    let new = os(last_name(bytes(to)));
    match dir.stat(&new, false) {
        Ok(s) if s.is_dir() => return Err(io::Error::from_raw_os_error(21)),
        Ok(_) if !force => return Err(io::Error::from_raw_os_error(17)),
        _ => {}
    }
    let tmp = near(|n| dir.open(n, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600).map(drop))?;
    let made: io::Result<(u64, u64)> = (|| {
        let mut w = dir.open(&tmp, O_WRONLY | O_NOFOLLOW, 0)?;
        let n = pass(&mut f, &mut w, level)?;
        // who may not give files away keeps it, without set-user-id
        let given = dir.chown(&tmp, Some(st.uid), Some(st.gid), false).is_ok();
        set_rights(&w, st.rights() & if given { 0o7777 } else { 0o777 })?;
        dir.set_times(&tmp, st.atime, st.mtime, false)?;
        w.sync_all()?;
        if force { dir.rename(&tmp, &dir, &new)? } else { dir.link(&dir, &tmp, &new, false).and_then(|()| dir.remove(&tmp, false))? }
        Ok(n)
    })();
    if made.is_err() {
        let _ = dir.remove(&tmp, false);
    }
    let n = made?;
    if !keep {
        dir.remove(&name, false)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let t: Vec<u8> = (0..300_000u32).flat_map(|n| (n / 7).to_le_bytes()).collect();
        for l in [1, 6, 9] {
            let (mut z, mut back) = (Vec::new(), Vec::new());
            let (a, b) = pass(&mut &t[..], &mut z, Some(l)).unwrap();
            assert_eq!((a, b as usize), (t.len() as u64, z.len()));
            assert_eq!(pass(&mut &z[..], &mut back, None).unwrap(), (z.len() as u64, t.len() as u64));
            assert!(back == t);
            assert!(pass(&mut &z[..z.len() - 9], &mut io::sink(), None).is_err());
        }
    }
}
