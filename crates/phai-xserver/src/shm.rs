//! MIT-SHM: pictures carried in memory two programs share. A segment is read and written by calls
//! (a file's by its descriptor, a System V one's by [`SysV`]), never by a slice over it, so a client
//! that changes it meanwhile changes only what is drawn, and one that shortens it only gets an error.
//! Pixmaps in shared memory are not offered.

use crate::server::*;
use crate::wire::*;
use std::fs::File;
use std::rc::Rc;

pub const OP: u8 = 129;
pub const EVENT: u8 = 64;
pub const ERROR: u8 = 128;

/// Memory shared by a System V id, held while it lives.
pub trait Mem {
    fn len(&self) -> u64;
    /// Bytes from `at` on; false when they are not all there.
    fn read(&self, at: u64, to: &mut [u8]) -> bool;
    fn write(&self, at: u64, from: &[u8]) -> bool;
}

/// What the machine has: segments by id, and memory made to be given to a client.
pub trait SysV {
    fn attach(&self, id: u32, read_only: bool) -> Option<Box<dyn Mem>>;
    fn make(&self, size: u64) -> Option<File>;
}

pub struct Seg {
    mem: Box<dyn Mem>,
    read_only: bool,
}

impl Mem for File {
    fn len(&self) -> u64 {
        self.metadata().map_or(0, |m| m.len())
    }
    #[cfg(unix)]
    fn read(&self, at: u64, to: &mut [u8]) -> bool {
        std::os::unix::fs::FileExt::read_exact_at(self, to, at).is_ok()
    }
    #[cfg(unix)]
    fn write(&self, at: u64, from: &[u8]) -> bool {
        std::os::unix::fs::FileExt::write_all_at(self, from, at).is_ok()
    }
    #[cfg(not(unix))]
    fn read(&self, at: u64, to: &mut [u8]) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = self;
        f.seek(SeekFrom::Start(at)).and_then(|_| f.read_exact(to)).is_ok()
    }
    #[cfg(not(unix))]
    fn write(&self, at: u64, from: &[u8]) -> bool {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = self;
        f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(from)).is_ok()
    }
}

impl Server {
    fn seg(&self, id: u32) -> R<Rc<Seg>> {
        match self.res.get(&id) {
            Some(Res::Seg(s)) => Ok(s.clone()),
            _ => bad(ERROR, id),
        }
    }

    pub fn shm_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => {
                let minor = if self.sysv.is_some() { 2 } else { 1 };
                self.reply(c, 0, Wr::default().u16(1).u16(minor).u16(0).u16(0).u8(2));
            }
            1 => {
                let (id, shmid, ro) = (self.new_id(c, r.u32()?)?, r.u32()?, r.u8()? != 0);
                let Some(mem) = self.sysv.as_ref().and_then(|s| s.attach(shmid, ro)) else { return bad(ACCESS, shmid) };
                self.add(id, Res::Seg(Rc::new(Seg { mem, read_only: ro })));
            }
            2 => {
                let id = r.u32()?;
                self.seg(id)?;
                self.free(id);
            }
            3 => self.shm_put(c, r)?,
            4 => {
                let (d, x, y, w, h, planes, format) = (r.u32()?, r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32, r.u32()?, r.u8()?);
                r.skip(3)?;
                let (seg, at) = (self.seg(r.u32()?)?, r.u32()?);
                if !(1..=2).contains(&format) {
                    return bad(VALUE, format as u32);
                }
                if seg.read_only {
                    return bad(ACCESS, d);
                }
                let (v, depth, visual) = self.read_image(d, format, (x, y, w, h), planes)?;
                if !seg.mem.write(at as u64, &v) {
                    return bad(ACCESS, at);
                }
                self.reply(c, depth, Wr::default().u32(visual).u32(v.len() as u32));
            }
            5 => return bad(IMPLEMENTATION, 0),
            6 => {
                let (id, ro) = (self.new_id(c, r.u32()?)?, r.u8()? != 0);
                let Some(f) = self.client(c).and_then(|c| c.fds.pop_front()) else { return bad(VALUE, id) };
                // a pipe or a device could keep the whole server waiting
                if !f.metadata().is_ok_and(|m| m.is_file()) {
                    return bad(ACCESS, id);
                }
                self.add(id, Res::Seg(Rc::new(Seg { mem: Box::new(f), read_only: ro })));
            }
            7 => {
                let (id, size, ro) = (self.new_id(c, r.u32()?)?, r.u32()? as u64, r.u8()? != 0);
                if size == 0 || size > MOST_PICTURE {
                    return bad(ALLOC, id);
                }
                let Some(f) = self.sysv.as_ref().and_then(|s| s.make(size)) else { return bad(ALLOC, id) };
                let Ok(theirs) = f.try_clone() else { return bad(ALLOC, id) };
                self.add(id, Res::Seg(Rc::new(Seg { mem: Box::new(f), read_only: ro })));
                self.reply_fd(c, 1, Wr::default(), theirs);
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    fn shm_put(&mut self, c: usize, mut r: Rd) -> R {
        let (d, gc, tw, th) = (r.u32()?, r.u32()?, r.u16()? as i32, r.u16()? as i32);
        let (sx, sy, w, h) = (r.u16()? as i32, r.u16()? as i32, r.u16()? as i32, r.u16()? as i32);
        let (x, y, depth, format, told) = (r.i16()?, r.i16()?, r.u8()?, r.u8()?, r.u8()? != 0);
        r.skip(1)?;
        let (id, at) = (r.u32()?, r.u32()?);
        let seg = self.seg(id)?;
        let t = self.aim_at(d, gc)?;
        if format > 2 {
            return bad(VALUE, format as u32);
        }
        if format == 0 && depth != 1 || format != 0 && depth != t.depth {
            return bad(MATCH, d);
        }
        if sx + w > tw || sy + h > th {
            return bad(VALUE, sx as u32);
        }
        // whole pixels: only the rows wanted are read
        let (line, rows, from) = if format == 2 && depth != 1 {
            let l = Self::line(tw, depth) as u64;
            (l, h, l * sy as u64)
        } else {
            ((tw as u64).div_ceil(32) * 4 * if format == 1 { depth as u64 } else { 1 }, th, 0)
        };
        let n = line * rows as u64;
        if n > MOST_PICTURE || at as u64 + from + n > seg.mem.len() {
            return bad(ACCESS, at);
        }
        let mut b = vec![0u8; n as usize];
        if !seg.mem.read(at as u64 + from, &mut b) {
            return bad(ACCESS, at);
        }
        let mut p = Self::unpack(&b, tw, rows, depth, format, 0)?;
        if format == 0 {
            let g = self.gc(gc)?;
            let (fg, bg) = (g.fg, g.bg);
            p.px.iter_mut().for_each(|q| *q = if *q != 0 { fg } else { bg });
        }
        self.put_picture(d, gc, &t, &p, sx, if from > 0 || rows == h { 0 } else { sy }, x, y, w, h)?;
        if told {
            self.send(c, ev(EVENT, 0).u32(d).u16(3).u8(OP).u8(0).u32(id).u32(at));
        }
        Ok(())
    }
}
