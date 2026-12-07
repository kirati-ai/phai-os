//! /dev/fuse and mount(2): a [`Server`] mounted at a folder and served until it is unmounted.
//!
//! The mount (as root): `fuse.phai` with `fd=N,rootmode=40000,user_id=U,group_id=G`, nosuid and
//! nodev. Without `allow_other` the kernel lets only processes of that person (uid and gid both)
//! into it, not even root's; without `default_permissions` it checks no rights itself, so the far
//! side's answer is the rule.
//!
//! What if: a request interrupted between the kernel's read and our answer (the write says
//! ENOENT: dropped); a read interrupted (EINTR, EAGAIN: read again); unmounted (ENODEV: serving
//! ends); the folder already has a dead mount from before (unmounted lazily first).

use crate::{PathFs, Server};
use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::raw::{c_char, c_int, c_ulong, c_void};
use std::os::unix::io::AsRawFd;

extern "C" {
    fn mount(source: *const c_char, target: *const c_char, fstype: *const c_char, flags: c_ulong, data: *const c_void) -> c_int;
    fn umount2(target: *const c_char, flags: c_int) -> c_int;
}

const MS_NOSUID: c_ulong = 2;
const MS_NODEV: c_ulong = 4;
const MNT_DETACH: c_int = 2;

/// The largest message the kernel writes: a write of `chunk` bytes and its headers, and never
/// under the kernel's own least (8 KiB).
fn buffer_size(chunk: u32) -> usize {
    (chunk as usize + 4096).max(8192 + 4096)
}

fn c(s: &str) -> io::Result<CString> {
    CString::new(s).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

/// /dev/fuse opened and mounted at `target` for the person `uid`/`gid`.
pub fn mount_at(target: &str, name: &str, uid: u32, gid: u32) -> io::Result<File> {
    let dev = OpenOptions::new().read(true).write(true).open("/dev/fuse")?;
    let data = format!("fd={},rootmode=40000,user_id={uid},group_id={gid}", dev.as_raw_fd());
    let (src, tgt, ty, data) = (c(name)?, c(target)?, c("fuse.phai")?, c(&data)?);
    // a mount left from before (phaid started again): let go of it first
    let _ = unmount(target);
    // SAFETY: mount(2) with NUL-ended strings that live through the call
    let r = unsafe { mount(src.as_ptr(), tgt.as_ptr(), ty.as_ptr(), MS_NOSUID | MS_NODEV, data.as_ptr() as *const c_void) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(dev)
}

/// Unmounts `target`, lazily: what is open there ends with ENOTCONN, and serving ends.
pub fn unmount(target: &str) -> io::Result<()> {
    let t = c(target)?;
    // SAFETY: umount2(2) with a NUL-ended string
    if unsafe { umount2(t.as_ptr(), MNT_DETACH) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Serves the kernel's requests until the mount goes away (or DESTROY).
pub fn serve<F: PathFs>(dev: &File, server: &mut Server<F>) -> io::Result<()> {
    let mut buf = vec![0u8; buffer_size(server.chunk)];
    loop {
        let n = match (&*dev).read(&mut buf) {
            Ok(n) => n,
            Err(e) => match e.raw_os_error() {
                // interrupted, or a request taken back before it was read
                Some(4) | Some(11) | Some(2) => continue,
                // unmounted
                Some(19) => return Ok(()),
                _ => return Err(e),
            },
        };
        if let Some(answer) = server.handle(&buf[..n]) {
            if let Err(e) = (&*dev).write_all(&answer) {
                match e.raw_os_error() {
                    // the request was interrupted meanwhile: its answer is not wanted
                    Some(2) => {}
                    Some(19) => return Ok(()),
                    _ => return Err(e),
                }
            }
        }
        if server.ended {
            return Ok(());
        }
    }
}
